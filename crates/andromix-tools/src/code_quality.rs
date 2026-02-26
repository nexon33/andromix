use crate::registry::{Tool, ToolExecutionResult};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Code quality analysis tool for various programming languages
pub struct CodeQualityTool;

impl CodeQualityTool {
    pub fn new() -> Self {
        Self
    }

    /// Analyze a single file for code quality issues
    fn analyze_file(&self, path: &Path) -> anyhow::Result<FileAnalysis> {
        let content = fs::read_to_string(path)?;
        let _extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");

        let language = self.detect_language(&path, &content);
        let lines = content.lines().collect::<Vec<_>>();
        let line_count = lines.len();

        let mut analysis = FileAnalysis {
            path: path.to_path_buf(),
            language: language.clone(),
            line_count,
            char_count: content.len(),
            issues: Vec::new(),
            metrics: CodeMetrics::default(),
        };

        // Generic analysis (applies to most languages)
        self.analyze_generic_issues(&lines, &mut analysis);

        // Language-specific analysis
        match language.as_str() {
            "rust" => self.analyze_rust(&lines, &mut analysis),
            "python" => self.analyze_python(&lines, &mut analysis),
            "javascript" | "typescript" => self.analyze_javascript(&lines, &mut analysis),
            "bash" | "shell" => self.analyze_shell(&lines, &mut analysis),
            _ => {}
        }

        // Calculate complexity metrics
        self.calculate_metrics(&lines, &mut analysis);

        Ok(analysis)
    }

    /// Detect programming language from file path and content
    fn detect_language(&self, path: &Path, content: &str) -> String {
        let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");

        match extension.to_lowercase().as_str() {
            "rs" => "rust".to_string(),
            "py" => "python".to_string(),
            "js" => "javascript".to_string(),
            "ts" => "typescript".to_string(),
            "sh" => "bash".to_string(),
            "bash" => "bash".to_string(),
            "zsh" => "shell".to_string(),
            "fish" => "shell".to_string(),
            "go" => "go".to_string(),
            "java" => "java".to_string(),
            "cpp" | "cc" | "cxx" => "cpp".to_string(),
            "c" => "c".to_string(),
            "h" | "hpp" => "c".to_string(),
            "json" => "json".to_string(),
            "yaml" | "yml" => "yaml".to_string(),
            "toml" => "toml".to_string(),
            "md" => "markdown".to_string(),
            _ => {
                // Try to detect from shebang or content
                if content.starts_with("#!/bin/bash") || content.starts_with("#!/usr/bin/bash") {
                    "bash".to_string()
                } else if content.starts_with("#!/usr/bin/env python")
                    || content.starts_with("#!/bin/python")
                {
                    "python".to_string()
                } else if content.starts_with("#!/usr/bin/env node") {
                    "javascript".to_string()
                } else {
                    "unknown".to_string()
                }
            }
        }
    }

    /// Analyze generic code quality issues that apply to most languages
    fn analyze_generic_issues(&self, lines: &[&str], analysis: &mut FileAnalysis) {
        for (i, line) in lines.iter().enumerate() {
            let line_num = i + 1;
            let trimmed = line.trim();

            // Long lines
            if line.len() > 100 {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::Style,
                    severity: IssueSeverity::Low,
                    message: format!("Line is {} characters long (>100)", line.len()),
                    suggestion: Some(
                        "Consider breaking long lines for better readability".to_string(),
                    ),
                });
            }

            // Trailing whitespace
            if line.ends_with(' ') || line.ends_with('\t') {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::Style,
                    severity: IssueSeverity::Low,
                    message: "Line has trailing whitespace".to_string(),
                    suggestion: Some("Remove trailing whitespace".to_string()),
                });
            }

            // Mixed tabs and spaces (basic check)
            if line.contains('\t') && line.contains("  ") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::Style,
                    severity: IssueSeverity::Medium,
                    message: "Mixed tabs and spaces for indentation".to_string(),
                    suggestion: Some(
                        "Use consistent indentation (either tabs or spaces)".to_string(),
                    ),
                });
            }

            // TODO/FIXME comments
            if trimmed.contains("TODO") || trimmed.contains("FIXME") || trimmed.contains("HACK") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::Maintenance,
                    severity: IssueSeverity::Low,
                    message: "Found TODO/FIXME comment".to_string(),
                    suggestion: Some("Consider addressing this technical debt".to_string()),
                });
            }
        }
    }

    /// Rust-specific analysis
    fn analyze_rust(&self, lines: &[&str], analysis: &mut FileAnalysis) {
        for (i, line) in lines.iter().enumerate() {
            let line_num = i + 1;
            let trimmed = line.trim();

            // Unwrap usage
            if trimmed.contains(".unwrap()") && !trimmed.starts_with("//") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::Safety,
                    severity: IssueSeverity::Medium,
                    message: "Use of .unwrap() can cause panics".to_string(),
                    suggestion: Some("Consider using .expect() with a descriptive message or proper error handling".to_string()),
                });
            }

            // Clone usage that might be unnecessary
            if trimmed.contains(".clone()") && !trimmed.starts_with("//") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::Performance,
                    severity: IssueSeverity::Low,
                    message: "Potentially unnecessary clone()".to_string(),
                    suggestion: Some(
                        "Review if cloning is necessary or if references can be used".to_string(),
                    ),
                });
            }

            // Magic numbers
            if let Some(_) = trimmed.chars().find(|c| c.is_numeric()) {
                if trimmed.contains("= ") && trimmed.chars().any(|c| c.is_numeric()) {
                    // Basic check for magic numbers (this is simplified)
                    let numbers: Vec<&str> = trimmed
                        .split_whitespace()
                        .filter(|s| s.parse::<i32>().is_ok() && *s != "0" && *s != "1")
                        .collect();

                    if !numbers.is_empty() && !trimmed.starts_with("//") {
                        analysis.issues.push(CodeIssue {
                            line_number: line_num,
                            issue_type: IssueType::Maintainability,
                            severity: IssueSeverity::Low,
                            message: "Potential magic number found".to_string(),
                            suggestion: Some(
                                "Consider using named constants for clarity".to_string(),
                            ),
                        });
                    }
                }
            }
        }
    }

    /// Python-specific analysis
    fn analyze_python(&self, lines: &[&str], analysis: &mut FileAnalysis) {
        for (i, line) in lines.iter().enumerate() {
            let line_num = i + 1;
            let trimmed = line.trim();

            // Global variables
            if trimmed.starts_with("global ") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::Design,
                    severity: IssueSeverity::Medium,
                    message: "Use of global variables".to_string(),
                    suggestion: Some(
                        "Consider using function parameters or class attributes instead"
                            .to_string(),
                    ),
                });
            }

            // Bare except
            if trimmed == "except:" {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::Safety,
                    severity: IssueSeverity::High,
                    message: "Bare except clause catches all exceptions".to_string(),
                    suggestion: Some("Specify specific exception types to catch".to_string()),
                });
            }

            // Print statements (should use logging)
            if trimmed.starts_with("print(") && !trimmed.starts_with("#") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::BestPractice,
                    severity: IssueSeverity::Low,
                    message: "Using print() for output".to_string(),
                    suggestion: Some(
                        "Consider using logging module for production code".to_string(),
                    ),
                });
            }
        }
    }

    /// JavaScript/TypeScript-specific analysis
    fn analyze_javascript(&self, lines: &[&str], analysis: &mut FileAnalysis) {
        for (i, line) in lines.iter().enumerate() {
            let line_num = i + 1;
            let trimmed = line.trim();

            // console.log usage
            if trimmed.contains("console.log(") && !trimmed.starts_with("//") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::BestPractice,
                    severity: IssueSeverity::Low,
                    message: "console.log() usage found".to_string(),
                    suggestion: Some(
                        "Remove debug console.log statements before production".to_string(),
                    ),
                });
            }

            // == vs === (loose equality)
            if trimmed.contains(" == ") && !trimmed.starts_with("//") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::BestPractice,
                    severity: IssueSeverity::Medium,
                    message: "Use of loose equality (==)".to_string(),
                    suggestion: Some("Use strict equality (===) instead".to_string()),
                });
            }

            // var usage (in modern JS)
            if trimmed.starts_with("var ") {
                analysis.issues.push(CodeIssue {
                    line_number: line_num,
                    issue_type: IssueType::BestPractice,
                    severity: IssueSeverity::Low,
                    message: "Use of 'var' keyword".to_string(),
                    suggestion: Some("Use 'let' or 'const' instead of 'var'".to_string()),
                });
            }
        }
    }

    /// Shell/Bash-specific analysis
    fn analyze_shell(&self, lines: &[&str], analysis: &mut FileAnalysis) {
        for (i, line) in lines.iter().enumerate() {
            let line_num = i + 1;
            let trimmed = line.trim();

            // Unquoted variables
            if trimmed.contains("$") && !trimmed.starts_with("#") {
                // Simple check for unquoted variables (this is basic)
                if trimmed.matches("$").count()
                    > trimmed.matches("\"$").count() + trimmed.matches("'$").count()
                {
                    analysis.issues.push(CodeIssue {
                        line_number: line_num,
                        issue_type: IssueType::Safety,
                        severity: IssueSeverity::Medium,
                        message: "Potentially unquoted variable".to_string(),
                        suggestion: Some(
                            "Quote variables to prevent word splitting: \"$var\"".to_string(),
                        ),
                    });
                }
            }

            // Missing set -e
            if i == 0
                && trimmed.starts_with("#!")
                && !lines.iter().any(|l| l.trim().starts_with("set -e"))
            {
                analysis.issues.push(CodeIssue {
                    line_number: 1,
                    issue_type: IssueType::Safety,
                    severity: IssueSeverity::Medium,
                    message: "Script doesn't use 'set -e'".to_string(),
                    suggestion: Some("Add 'set -e' to exit on first error".to_string()),
                });
            }
        }
    }

    /// Calculate code metrics
    fn calculate_metrics(&self, lines: &[&str], analysis: &mut FileAnalysis) {
        let mut blank_lines = 0;
        let mut comment_lines = 0;
        let mut code_lines = 0;
        let mut max_nesting = 0;
        let mut current_nesting = 0;

        for line in lines {
            let trimmed = line.trim();

            if trimmed.is_empty() {
                blank_lines += 1;
            } else if trimmed.starts_with("//")
                || trimmed.starts_with("#")
                || trimmed.starts_with("/*")
            {
                comment_lines += 1;
            } else {
                code_lines += 1;

                // Simple nesting level calculation
                let open_braces = line.matches('{').count() + line.matches('(').count();
                let close_braces = line.matches('}').count() + line.matches(')').count();

                current_nesting += open_braces;
                max_nesting = max_nesting.max(current_nesting);
                current_nesting = current_nesting.saturating_sub(close_braces);
            }
        }

        analysis.metrics = CodeMetrics {
            code_lines,
            blank_lines,
            comment_lines,
            max_nesting_level: max_nesting,
            comment_ratio: if code_lines > 0 {
                (comment_lines as f64 / (code_lines + comment_lines) as f64 * 100.0) as u32
            } else {
                0
            },
        };
    }

    /// Generate summary report for multiple files
    fn generate_summary(&self, analyses: &[FileAnalysis]) -> QualitySummary {
        let total_files = analyses.len();
        let total_lines: usize = analyses.iter().map(|a| a.line_count).sum();
        let total_issues: usize = analyses.iter().map(|a| a.issues.len()).sum();

        let mut language_breakdown = HashMap::new();
        let mut severity_breakdown = HashMap::new();
        let mut issue_type_breakdown = HashMap::new();

        for analysis in analyses {
            *language_breakdown
                .entry(analysis.language.clone())
                .or_insert(0) += 1;

            for issue in &analysis.issues {
                *severity_breakdown
                    .entry(format!("{:?}", issue.severity))
                    .or_insert(0) += 1;
                *issue_type_breakdown
                    .entry(format!("{:?}", issue.issue_type))
                    .or_insert(0) += 1;
            }
        }

        QualitySummary {
            total_files,
            total_lines,
            total_issues,
            language_breakdown,
            severity_breakdown,
            issue_type_breakdown,
        }
    }
}

#[derive(Debug, Clone)]
struct FileAnalysis {
    path: PathBuf,
    language: String,
    line_count: usize,
    #[allow(dead_code)]
    char_count: usize,
    issues: Vec<CodeIssue>,
    metrics: CodeMetrics,
}

#[derive(Debug, Clone)]
struct CodeIssue {
    line_number: usize,
    issue_type: IssueType,
    severity: IssueSeverity,
    message: String,
    suggestion: Option<String>,
}

#[derive(Debug, Clone)]
enum IssueType {
    Style,
    Safety,
    Performance,
    Maintainability,
    BestPractice,
    Design,
    Maintenance,
}

#[derive(Debug, Clone)]
enum IssueSeverity {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Default)]
struct CodeMetrics {
    code_lines: usize,
    blank_lines: usize,
    comment_lines: usize,
    max_nesting_level: usize,
    comment_ratio: u32, // Percentage
}

#[derive(Debug)]
struct QualitySummary {
    total_files: usize,
    total_lines: usize,
    total_issues: usize,
    language_breakdown: HashMap<String, usize>,
    severity_breakdown: HashMap<String, usize>,
    issue_type_breakdown: HashMap<String, usize>,
}

impl Default for CodeQualityTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Tool for CodeQualityTool {
    fn name(&self) -> &str {
        "CodeQuality"
    }

    fn description(&self) -> &str {
        "Analyze code quality, detect potential issues, and provide improvement suggestions for various programming languages."
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "File or directory path to analyze (default: current directory)"
                },
                "extensions": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "File extensions to include (e.g., [\"rs\", \"py\", \"js\"])"
                },
                "max_files": {
                    "type": "integer",
                    "description": "Maximum number of files to analyze (default: 50)",
                    "default": 50,
                    "minimum": 1,
                    "maximum": 200
                },
                "severity_filter": {
                    "type": "string",
                    "enum": ["High", "Medium", "Low", "All"],
                    "description": "Minimum severity level to report (default: All)",
                    "default": "All"
                },
                "show_metrics": {
                    "type": "boolean",
                    "description": "Include code metrics in the output (default: true)",
                    "default": true
                }
            }
        })
    }

    async fn execute(&self, input: Value) -> ToolExecutionResult {
        let path_str = input.get("path").and_then(|v| v.as_str()).unwrap_or(".");

        let path = PathBuf::from(path_str);

        if !path.exists() {
            return ToolExecutionResult::error(format!("Path '{}' does not exist", path_str));
        }

        let extensions: Vec<String> = input
            .get("extensions")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.to_lowercase())
                    .collect()
            })
            .unwrap_or_else(|| {
                vec![
                    "rs", "py", "js", "ts", "sh", "bash", "go", "java", "cpp", "c", "h",
                ]
                .iter()
                .map(|s| s.to_string())
                .collect()
            });

        let max_files = input
            .get("max_files")
            .and_then(|v| v.as_u64())
            .unwrap_or(50) as usize;

        let severity_filter = input
            .get("severity_filter")
            .and_then(|v| v.as_str())
            .unwrap_or("All");

        let show_metrics = input
            .get("show_metrics")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        // Collect files to analyze
        let mut files_to_analyze = Vec::new();

        if path.is_file() {
            files_to_analyze.push(path);
        } else {
            // Walk directory
            fn collect_files(
                dir: &Path,
                extensions: &[String],
                files: &mut Vec<PathBuf>,
                max_files: usize,
            ) -> anyhow::Result<()> {
                if files.len() >= max_files {
                    return Ok(());
                }

                for entry in fs::read_dir(dir)? {
                    let entry = entry?;
                    let path = entry.path();

                    if path.is_dir() {
                        // Skip hidden directories
                        if path.file_name().unwrap().to_string_lossy().starts_with('.') {
                            continue;
                        }
                        collect_files(&path, extensions, files, max_files)?;
                    } else if path.is_file() {
                        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                            if extensions.contains(&ext.to_lowercase()) {
                                files.push(path);
                                if files.len() >= max_files {
                                    break;
                                }
                            }
                        }
                    }
                }
                Ok(())
            }

            if let Err(e) = collect_files(&path, &extensions, &mut files_to_analyze, max_files) {
                return ToolExecutionResult::error(format!("Error collecting files: {}", e));
            }
        }

        if files_to_analyze.is_empty() {
            return ToolExecutionResult::text(
                "No files found to analyze with the specified extensions.",
            );
        }

        // Analyze files
        let mut analyses = Vec::new();
        for file_path in files_to_analyze {
            match self.analyze_file(&file_path) {
                Ok(analysis) => analyses.push(analysis),
                Err(e) => {
                    // Continue with other files if one fails
                    eprintln!("Failed to analyze {}: {}", file_path.display(), e);
                }
            }
        }

        if analyses.is_empty() {
            return ToolExecutionResult::error("No files could be analyzed successfully");
        }

        // Generate report
        let summary = self.generate_summary(&analyses);
        let mut output = Vec::new();

        output.push(format!("# Code Quality Analysis Report\n"));
        output.push(format!(
            "**Files analyzed:** {} ({} total lines)",
            summary.total_files, summary.total_lines
        ));
        output.push(format!(
            "**Total issues found:** {}\n",
            summary.total_issues
        ));

        // Language breakdown
        if !summary.language_breakdown.is_empty() {
            output.push("## Language Distribution".to_string());
            for (lang, count) in &summary.language_breakdown {
                output.push(format!("- {}: {} files", lang, count));
            }
            output.push("".to_string());
        }

        // Issue summary
        if summary.total_issues > 0 {
            output.push("## Issue Summary".to_string());

            if !summary.severity_breakdown.is_empty() {
                output.push("### By Severity".to_string());
                for (severity, count) in &summary.severity_breakdown {
                    output.push(format!("- {}: {} issues", severity, count));
                }
                output.push("".to_string());
            }

            if !summary.issue_type_breakdown.is_empty() {
                output.push("### By Type".to_string());
                for (issue_type, count) in &summary.issue_type_breakdown {
                    output.push(format!("- {}: {} issues", issue_type, count));
                }
                output.push("".to_string());
            }
        }

        // Detailed issues
        if summary.total_issues > 0 {
            output.push("## Detailed Issues".to_string());

            for analysis in &analyses {
                if !analysis.issues.is_empty() {
                    output.push(format!(
                        "### {} ({})",
                        analysis.path.display(),
                        analysis.language
                    ));

                    let mut filtered_issues: Vec<_> = analysis
                        .issues
                        .iter()
                        .filter(|issue| match severity_filter {
                            "High" => matches!(issue.severity, IssueSeverity::High),
                            "Medium" => matches!(
                                issue.severity,
                                IssueSeverity::High | IssueSeverity::Medium
                            ),
                            "Low" | "All" => true,
                            _ => true,
                        })
                        .collect();

                    filtered_issues.sort_by_key(|issue| issue.line_number);

                    for issue in filtered_issues {
                        let severity_icon = match issue.severity {
                            IssueSeverity::High => "🔴",
                            IssueSeverity::Medium => "🟡",
                            IssueSeverity::Low => "🔵",
                        };

                        output.push(format!(
                            "- **Line {}** {} [{:?}] {}",
                            issue.line_number, severity_icon, issue.issue_type, issue.message
                        ));

                        if let Some(suggestion) = &issue.suggestion {
                            output.push(format!("  💡 *Suggestion: {}*", suggestion));
                        }
                    }
                    output.push("".to_string());
                }
            }
        }

        // Metrics summary
        if show_metrics && !analyses.is_empty() {
            output.push("## Code Metrics Summary".to_string());

            let total_code_lines: usize = analyses.iter().map(|a| a.metrics.code_lines).sum();
            let total_comment_lines: usize = analyses.iter().map(|a| a.metrics.comment_lines).sum();
            let total_blank_lines: usize = analyses.iter().map(|a| a.metrics.blank_lines).sum();
            let avg_comment_ratio = if !analyses.is_empty() {
                analyses
                    .iter()
                    .map(|a| a.metrics.comment_ratio as f64)
                    .sum::<f64>()
                    / analyses.len() as f64
            } else {
                0.0
            };
            let max_nesting = analyses
                .iter()
                .map(|a| a.metrics.max_nesting_level)
                .max()
                .unwrap_or(0);

            output.push(format!("- **Code lines:** {}", total_code_lines));
            output.push(format!("- **Comment lines:** {}", total_comment_lines));
            output.push(format!("- **Blank lines:** {}", total_blank_lines));
            output.push(format!(
                "- **Average comment ratio:** {:.1}%",
                avg_comment_ratio
            ));
            output.push(format!("- **Maximum nesting level:** {}", max_nesting));
        }

        // Recommendations
        if summary.total_issues > 0 {
            output.push("\n## Recommendations".to_string());
            output.push("1. Address high-severity issues first".to_string());
            output.push("2. Focus on safety and security-related warnings".to_string());
            output.push("3. Maintain consistent code style across the project".to_string());
            output.push("4. Consider adding more comments for complex code sections".to_string());
            output.push(
                "5. Review and refactor highly nested code for better readability".to_string(),
            );
        } else {
            output.push("\n✅ **Great job!** No issues found in the analyzed code.".to_string());
        }

        ToolExecutionResult::text(output.join("\n"))
    }
}
