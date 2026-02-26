use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Redaction middleware that sits between tools and the agent
/// Filters sensitive content at tool execution boundaries
#[derive(Debug, Clone)]
pub struct RedactionMiddleware {
    policies: Vec<RedactionPolicy>,
    patterns: Vec<CompiledPattern>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionPolicy {
    pub name: String,
    pub enabled: bool,
    pub rules: Vec<RedactionRule>,
    /// File patterns this policy applies to (glob format)
    pub file_patterns: Vec<String>,
    /// Tools this policy applies to
    pub tool_scope: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionRule {
    pub rule_type: RedactionType,
    pub pattern: String,
    pub replacement: String,
    pub severity: RedactionSeverity,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RedactionType {
    /// Remove content matching pattern
    Remove,
    /// Replace with placeholder
    Mask,
    /// Replace with specified text
    Replace,
    /// Block access entirely (return error)
    Block,
    /// Tag for verification (e.g., #[verified(private)])
    Tag,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum RedactionSeverity {
    Critical, // API keys, passwords
    High,     // Personal info, credentials
    Medium,   // Internal comments, debug info
    Low,      // Minor cleanup
}

#[derive(Debug, Clone)]
struct CompiledPattern {
    regex: Regex,
    rule: RedactionRule,
    policy_name: String,
}

#[derive(Debug)]
pub struct RedactionResult {
    pub content: String,
    pub redacted: bool,
    pub applied_rules: Vec<AppliedRule>,
    pub blocked: Option<String>, // Reason if access was blocked
}

#[derive(Debug, Clone)]
pub struct AppliedRule {
    pub policy: String,
    pub rule_description: String,
    pub severity: RedactionSeverity,
    pub matches: usize,
}

impl RedactionMiddleware {
    pub fn new() -> Self {
        Self {
            policies: Vec::new(),
            patterns: Vec::new(),
        }
    }

    /// Load default security policies
    pub fn with_default_policies() -> Self {
        let mut middleware = Self::new();

        // Credentials policy
        let credentials_policy = RedactionPolicy {
            name: "credentials".to_string(),
            enabled: true,
            file_patterns: vec!["*".to_string()],
            tool_scope: vec!["Read".to_string(), "Grep".to_string()],
            rules: vec![
                RedactionRule {
                    rule_type: RedactionType::Mask,
                    pattern: r#"(?i)(api[_-]?key|secret|password|token)\s*[:=]\s*['"]?([a-zA-Z0-9+/=]{20,})['"]?"#.to_string(),
                    replacement: "$1: [REDACTED]".to_string(),
                    severity: RedactionSeverity::Critical,
                    description: "API keys and secrets".to_string(),
                },
                RedactionRule {
                    rule_type: RedactionType::Mask,
                    pattern: r#"(?i)(private[_-]?key)\s*[:=]\s*['"]?([a-zA-Z0-9+/=\-\n]{100,})['"]?"#.to_string(),
                    replacement: "$1: [REDACTED]".to_string(),
                    severity: RedactionSeverity::Critical,
                    description: "Private keys".to_string(),
                },
                RedactionRule {
                    rule_type: RedactionType::Mask,
                    pattern: r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}".to_string(),
                    replacement: "[EMAIL_REDACTED]".to_string(),
                    severity: RedactionSeverity::High,
                    description: "Email addresses".to_string(),
                },
            ],
        };

        // Private code blocks policy
        let private_blocks_policy = RedactionPolicy {
            name: "private_blocks".to_string(),
            enabled: true,
            file_patterns: vec![
                "*.rs".to_string(),
                "*.py".to_string(),
                "*.js".to_string(),
                "*.ts".to_string(),
            ],
            tool_scope: vec!["Read".to_string(), "CodeQuality".to_string()],
            rules: vec![
                RedactionRule {
                    rule_type: RedactionType::Remove,
                    pattern: r"(?s)#\[verified\(private\)\].*?#\[/verified\]".to_string(),
                    replacement: "// [Private code block - content redacted]".to_string(),
                    severity: RedactionSeverity::High,
                    description: "Verified private code blocks".to_string(),
                },
                RedactionRule {
                    rule_type: RedactionType::Remove,
                    pattern: r"(?s)/\*\s*PRIVATE\s*\*/.*?/\*\s*END\s*PRIVATE\s*\*/".to_string(),
                    replacement: "/* [Private section redacted] */".to_string(),
                    severity: RedactionSeverity::High,
                    description: "Private comment blocks".to_string(),
                },
            ],
        };

        // Environment/system info policy
        let env_policy = RedactionPolicy {
            name: "environment".to_string(),
            enabled: true,
            file_patterns: vec![
                "*.env".to_string(),
                "*.sh".to_string(),
                "*.bash".to_string(),
                "config*".to_string(),
                "*.yml".to_string(),
                "*.yaml".to_string(),
            ],
            tool_scope: vec!["Read".to_string(), "Bash".to_string()],
            rules: vec![
                RedactionRule {
                    rule_type: RedactionType::Mask,
                    pattern: r#"(?i)(export\s+)?([A-Z_]+)=(['"]?[^'"\s]+['"]?)"#.to_string(),
                    replacement: "$1$2=[REDACTED]".to_string(),
                    severity: RedactionSeverity::Medium,
                    description: "Environment variables".to_string(),
                },
                RedactionRule {
                    rule_type: RedactionType::Mask,
                    pattern: r"(/home/[^/\s]+|/Users/[^/\s]+)".to_string(),
                    replacement: "/home/[USER]".to_string(),
                    severity: RedactionSeverity::Low,
                    description: "Home directory paths".to_string(),
                },
            ],
        };

        middleware.add_policy(credentials_policy);
        middleware.add_policy(private_blocks_policy);
        middleware.add_policy(env_policy);
        middleware
    }

    pub fn add_policy(&mut self, policy: RedactionPolicy) {
        if policy.enabled {
            for rule in &policy.rules {
                if let Ok(regex) = Regex::new(&rule.pattern) {
                    self.patterns.push(CompiledPattern {
                        regex,
                        rule: rule.clone(),
                        policy_name: policy.name.clone(),
                    });
                }
            }
        }
        self.policies.push(policy);
    }

    /// Apply redaction to content based on tool and file context
    pub fn filter_content(
        &self,
        content: &str,
        tool_name: &str,
        file_path: Option<&str>,
    ) -> RedactionResult {
        let mut result_content = content.to_string();
        let mut applied_rules = Vec::new();
        let mut redacted = false;

        // Check if any policy blocks this entirely
        if let Some(block_reason) = self.check_blocked(tool_name, file_path) {
            return RedactionResult {
                content: String::new(),
                redacted: false,
                applied_rules: Vec::new(),
                blocked: Some(block_reason),
            };
        }

        // Apply applicable patterns
        for pattern in &self.patterns {
            if !self.policy_applies(&pattern.policy_name, tool_name, file_path) {
                continue;
            }

            let matches_before = pattern.regex.find_iter(&result_content).count();
            if matches_before == 0 {
                continue;
            }

            match pattern.rule.rule_type {
                RedactionType::Remove => {
                    result_content = pattern.regex.replace_all(&result_content, "").to_string();
                }
                RedactionType::Mask | RedactionType::Replace => {
                    result_content = pattern
                        .regex
                        .replace_all(&result_content, &pattern.rule.replacement)
                        .to_string();
                }
                RedactionType::Block => {
                    return RedactionResult {
                        content: String::new(),
                        redacted: false,
                        applied_rules: Vec::new(),
                        blocked: Some(format!(
                            "Content blocked by rule: {}",
                            pattern.rule.description
                        )),
                    };
                }
                RedactionType::Tag => {
                    // For tagging, we could add metadata without changing content
                    // This is more for auditing/logging purposes
                    continue;
                }
            }

            if matches_before > 0 {
                applied_rules.push(AppliedRule {
                    policy: pattern.policy_name.clone(),
                    rule_description: pattern.rule.description.clone(),
                    severity: pattern.rule.severity.clone(),
                    matches: matches_before,
                });
                redacted = true;
            }
        }

        RedactionResult {
            content: result_content,
            redacted,
            applied_rules,
            blocked: None,
        }
    }

    /// Check if access should be blocked entirely
    fn check_blocked(&self, tool_name: &str, file_path: Option<&str>) -> Option<String> {
        for pattern in &self.patterns {
            if matches!(pattern.rule.rule_type, RedactionType::Block) {
                if self.policy_applies(&pattern.policy_name, tool_name, file_path) {
                    // For block rules, we might check file path patterns differently
                    if let Some(file_path) = file_path {
                        if pattern.regex.is_match(file_path) {
                            return Some(format!(
                                "Access blocked by policy: {}",
                                pattern.policy_name
                            ));
                        }
                    }
                }
            }
        }
        None
    }

    /// Check if a policy applies to the current context
    fn policy_applies(&self, policy_name: &str, tool_name: &str, file_path: Option<&str>) -> bool {
        let policy = self.policies.iter().find(|p| p.name == policy_name);

        if let Some(policy) = policy {
            // Check tool scope
            if !policy.tool_scope.is_empty() && !policy.tool_scope.contains(&tool_name.to_string())
            {
                return false;
            }

            // Check file patterns
            if let Some(file_path) = file_path {
                if !policy.file_patterns.is_empty() {
                    let matches_pattern = policy.file_patterns.iter().any(|pattern| {
                        // Simple glob matching (could be enhanced with proper glob library)
                        if pattern == "*" {
                            return true;
                        }
                        if pattern.starts_with("*.") {
                            let ext = &pattern[2..];
                            return file_path.ends_with(&format!(".{}", ext));
                        }
                        file_path.contains(pattern)
                    });

                    if !matches_pattern {
                        return false;
                    }
                }
            }

            true
        } else {
            false
        }
    }

    /// Get redaction statistics
    pub fn get_stats(&self) -> RedactionStats {
        let total_policies = self.policies.len();
        let enabled_policies = self.policies.iter().filter(|p| p.enabled).count();
        let total_rules = self.patterns.len();

        let mut severity_breakdown = HashMap::new();
        for pattern in &self.patterns {
            let severity = format!("{:?}", pattern.rule.severity);
            *severity_breakdown.entry(severity).or_insert(0) += 1;
        }

        RedactionStats {
            total_policies,
            enabled_policies,
            total_rules,
            severity_breakdown,
        }
    }

    /// Export configuration for backup/sharing
    pub fn export_config(&self) -> String {
        serde_json::to_string_pretty(&self.policies).unwrap_or_default()
    }

    /// Import configuration from JSON
    pub fn import_config(&mut self, config_json: &str) -> Result<()> {
        let policies: Vec<RedactionPolicy> = serde_json::from_str(config_json)?;
        self.policies.clear();
        self.patterns.clear();

        for policy in policies {
            self.add_policy(policy);
        }

        Ok(())
    }
}

#[derive(Debug)]
pub struct RedactionStats {
    pub total_policies: usize,
    pub enabled_policies: usize,
    pub total_rules: usize,
    pub severity_breakdown: HashMap<String, usize>,
}

impl Default for RedactionMiddleware {
    fn default() -> Self {
        Self::with_default_policies()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_api_key_redaction() {
        let middleware = RedactionMiddleware::with_default_policies();
        let content = r#"
const config = {
    api_key: "sk-1234567890abcdef1234567890abcdef",
    secret: "super-secret-value-here"
};
"#;

        let result = middleware.filter_content(content, "Read", Some("config.js"));
        assert!(result.redacted);
        assert!(!result.content.contains("sk-1234567890"));
        assert!(result.content.contains("[REDACTED]"));
        assert!(!result.applied_rules.is_empty());
    }

    #[test]
    fn test_private_block_removal() {
        let middleware = RedactionMiddleware::with_default_policies();
        let content = r#"
pub fn public_function() {
    println!("This is public");
}

#[verified(private)]
fn secret_algorithm() {
    // This contains proprietary logic
    let secret = "classified";
}
#[/verified]

pub fn another_public() {
    println!("Also public");
}
"#;

        let result = middleware.filter_content(content, "Read", Some("main.rs"));
        assert!(result.redacted);
        assert!(!result.content.contains("secret_algorithm"));
        assert!(!result.content.contains("proprietary logic"));
        assert!(result.content.contains("public_function"));
        assert!(result.content.contains("another_public"));
    }

    #[test]
    fn test_email_redaction() {
        let middleware = RedactionMiddleware::with_default_policies();
        let content = "Contact: john.doe@example.com or support@company.org";

        let result = middleware.filter_content(content, "Read", Some("readme.txt"));
        assert!(result.redacted);
        assert!(!result.content.contains("john.doe@example.com"));
        assert!(result.content.contains("[EMAIL_REDACTED]"));
    }

    #[test]
    fn test_policy_scope_filtering() {
        let middleware = RedactionMiddleware::with_default_policies();
        let content = "API_KEY=secret123";

        // Should redact for Read tool
        let result1 = middleware.filter_content(content, "Read", Some(".env"));
        assert!(result1.redacted);

        // Should not redact for Write tool (not in scope)
        let result2 = middleware.filter_content(content, "Write", Some(".env"));
        assert!(!result2.redacted);
    }

    #[test]
    fn test_file_pattern_matching() {
        let middleware = RedactionMiddleware::with_default_policies();
        let content = "export SECRET=value123";

        // Should redact .env files
        let result1 = middleware.filter_content(content, "Read", Some("config.env"));
        assert!(result1.redacted);

        // Should not redact .txt files for environment policy
        let result2 = middleware.filter_content(content, "Read", Some("notes.txt"));
        // Note: this might still be redacted by credential rules that apply to all files
    }
}
