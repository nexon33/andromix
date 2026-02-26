//! Language Runtime Stubs and Integration Layer
//!
//! This module provides runtime integration for different programming languages
//! within the Polyglot ecosystem, enabling seamless cross-language execution.

use crate::SupportedLanguage;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::process::Command;

/// Runtime execution environment for different languages
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeEnvironment {
    pub language: SupportedLanguage,
    pub version: String,
    pub executable_path: Option<String>,
    pub environment_vars: HashMap<String, String>,
    pub available: bool,
}

/// Code execution result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub execution_time_ms: u64,
}

/// Cross-language execution manager
pub struct PolyglotRuntime {
    environments: HashMap<SupportedLanguage, RuntimeEnvironment>,
    temp_dir: std::path::PathBuf,
}

impl PolyglotRuntime {
    /// Create a new polyglot runtime
    pub async fn new() -> Result<Self> {
        let temp_dir = std::env::temp_dir().join("andromix-polyglot");
        tokio::fs::create_dir_all(&temp_dir)
            .await
            .context("Failed to create temp directory")?;

        let mut runtime = Self {
            environments: HashMap::new(),
            temp_dir,
        };

        // Detect available language environments
        runtime.detect_environments().await?;

        Ok(runtime)
    }

    /// Detect available language runtime environments
    async fn detect_environments(&mut self) -> Result<()> {
        // Rust
        self.environments
            .insert(SupportedLanguage::Rust, self.detect_rust().await);

        // Python
        self.environments
            .insert(SupportedLanguage::Python, self.detect_python().await);

        // JavaScript/Node.js
        self.environments
            .insert(SupportedLanguage::JavaScript, self.detect_node().await);

        // TypeScript
        self.environments.insert(
            SupportedLanguage::TypeScript,
            self.detect_typescript().await,
        );

        // Go
        self.environments
            .insert(SupportedLanguage::Go, self.detect_go().await);

        // C (via GCC/Clang)
        self.environments
            .insert(SupportedLanguage::C, self.detect_c().await);

        // C++
        self.environments
            .insert(SupportedLanguage::Cpp, self.detect_cpp().await);

        // Java
        self.environments
            .insert(SupportedLanguage::Java, self.detect_java().await);

        // Bash
        self.environments
            .insert(SupportedLanguage::Bash, self.detect_bash().await);

        Ok(())
    }

    /// Detect Rust environment
    async fn detect_rust(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("rustc").arg("--version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("unknown")
                    .to_string();
                (true, version, Some("rustc".to_string()))
            }
            Err(_) => (false, "not found".to_string(), None),
        };

        RuntimeEnvironment {
            language: SupportedLanguage::Rust,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Detect Python environment
    async fn detect_python(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("python3").arg("--version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str.trim().replace("Python ", "");
                (true, version, Some("python3".to_string()))
            }
            Err(_) => match Command::new("python").arg("--version").output() {
                Ok(output) => {
                    let version_str = String::from_utf8_lossy(&output.stdout);
                    let version = version_str.trim().replace("Python ", "");
                    (true, version, Some("python".to_string()))
                }
                Err(_) => (false, "not found".to_string(), None),
            },
        };

        RuntimeEnvironment {
            language: SupportedLanguage::Python,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Detect Node.js environment
    async fn detect_node(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("node").arg("--version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str.trim().to_string();
                (true, version, Some("node".to_string()))
            }
            Err(_) => (false, "not found".to_string(), None),
        };

        RuntimeEnvironment {
            language: SupportedLanguage::JavaScript,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Detect TypeScript environment
    async fn detect_typescript(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("tsc").arg("--version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str.trim().replace("Version ", "");
                (true, version, Some("tsc".to_string()))
            }
            Err(_) => (false, "not found".to_string(), None),
        };

        RuntimeEnvironment {
            language: SupportedLanguage::TypeScript,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Detect Go environment
    async fn detect_go(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("go").arg("version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str
                    .split_whitespace()
                    .nth(2)
                    .unwrap_or("unknown")
                    .to_string();
                (true, version, Some("go".to_string()))
            }
            Err(_) => (false, "not found".to_string(), None),
        };

        RuntimeEnvironment {
            language: SupportedLanguage::Go,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Detect C compiler environment
    async fn detect_c(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("gcc").arg("--version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str.lines().next().unwrap_or("unknown").to_string();
                (true, version, Some("gcc".to_string()))
            }
            Err(_) => match Command::new("clang").arg("--version").output() {
                Ok(output) => {
                    let version_str = String::from_utf8_lossy(&output.stdout);
                    let version = version_str.lines().next().unwrap_or("unknown").to_string();
                    (true, version, Some("clang".to_string()))
                }
                Err(_) => (false, "not found".to_string(), None),
            },
        };

        RuntimeEnvironment {
            language: SupportedLanguage::C,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Detect C++ compiler environment
    async fn detect_cpp(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("g++").arg("--version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str.lines().next().unwrap_or("unknown").to_string();
                (true, version, Some("g++".to_string()))
            }
            Err(_) => match Command::new("clang++").arg("--version").output() {
                Ok(output) => {
                    let version_str = String::from_utf8_lossy(&output.stdout);
                    let version = version_str.lines().next().unwrap_or("unknown").to_string();
                    (true, version, Some("clang++".to_string()))
                }
                Err(_) => (false, "not found".to_string(), None),
            },
        };

        RuntimeEnvironment {
            language: SupportedLanguage::Cpp,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Detect Java environment
    async fn detect_java(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("java").arg("--version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str.lines().next().unwrap_or("unknown").to_string();
                (true, version, Some("java".to_string()))
            }
            Err(_) => (false, "not found".to_string(), None),
        };

        RuntimeEnvironment {
            language: SupportedLanguage::Java,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Detect Bash environment
    async fn detect_bash(&self) -> RuntimeEnvironment {
        let (available, version, path) = match Command::new("bash").arg("--version").output() {
            Ok(output) => {
                let version_str = String::from_utf8_lossy(&output.stdout);
                let version = version_str.lines().next().unwrap_or("unknown").to_string();
                (true, version, Some("bash".to_string()))
            }
            Err(_) => (false, "not found".to_string(), None),
        };

        RuntimeEnvironment {
            language: SupportedLanguage::Bash,
            version,
            executable_path: path,
            environment_vars: HashMap::new(),
            available,
        }
    }

    /// Execute code in the specified language
    pub async fn execute_code(
        &self,
        code: &str,
        language: SupportedLanguage,
    ) -> Result<ExecutionResult> {
        let env = self
            .environments
            .get(&language)
            .context("Unsupported language for execution")?;

        if !env.available {
            return Err(anyhow::anyhow!(
                "Language environment not available: {:?}",
                language
            ));
        }

        let start_time = std::time::Instant::now();

        let result = match language {
            SupportedLanguage::Rust => self.execute_rust(code).await?,
            SupportedLanguage::Python => self.execute_python(code).await?,
            SupportedLanguage::JavaScript => self.execute_javascript(code).await?,
            SupportedLanguage::TypeScript => self.execute_typescript(code).await?,
            SupportedLanguage::Go => self.execute_go(code).await?,
            SupportedLanguage::C => self.execute_c(code).await?,
            SupportedLanguage::Cpp => self.execute_cpp(code).await?,
            SupportedLanguage::Java => self.execute_java(code).await?,
            SupportedLanguage::Bash => self.execute_bash(code).await?,
            _ => {
                return Err(anyhow::anyhow!(
                    "Language execution not implemented: {:?}",
                    language
                ))
            }
        };

        let execution_time = start_time.elapsed().as_millis() as u64;

        Ok(ExecutionResult {
            stdout: result.0,
            stderr: result.1,
            exit_code: result.2,
            execution_time_ms: execution_time,
        })
    }

    /// Execute Rust code
    async fn execute_rust(&self, code: &str) -> Result<(String, String, i32)> {
        let filename = format!("temp_{}.rs", uuid::Uuid::new_v4());
        let source_path = self.temp_dir.join(&filename);
        let binary_path = self.temp_dir.join(&filename.replace(".rs", ""));

        // Write code to temporary file
        tokio::fs::write(&source_path, code).await?;

        // Compile
        let compile_output = Command::new("rustc")
            .args(&[
                source_path.to_str().unwrap(),
                "-o",
                binary_path.to_str().unwrap(),
            ])
            .output()?;

        if !compile_output.status.success() {
            return Ok((
                String::new(),
                String::from_utf8_lossy(&compile_output.stderr).to_string(),
                compile_output.status.code().unwrap_or(-1),
            ));
        }

        // Execute
        let run_output = Command::new(&binary_path).output()?;

        // Clean up
        let _ = tokio::fs::remove_file(&source_path).await;
        let _ = tokio::fs::remove_file(&binary_path).await;

        Ok((
            String::from_utf8_lossy(&run_output.stdout).to_string(),
            String::from_utf8_lossy(&run_output.stderr).to_string(),
            run_output.status.code().unwrap_or(-1),
        ))
    }

    /// Execute Python code
    async fn execute_python(&self, code: &str) -> Result<(String, String, i32)> {
        let filename = format!("temp_{}.py", uuid::Uuid::new_v4());
        let file_path = self.temp_dir.join(&filename);

        tokio::fs::write(&file_path, code).await?;

        let output = Command::new("python3")
            .arg(file_path.to_str().unwrap())
            .output()?;

        let _ = tokio::fs::remove_file(&file_path).await;

        Ok((
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
            output.status.code().unwrap_or(-1),
        ))
    }

    /// Execute JavaScript code
    async fn execute_javascript(&self, code: &str) -> Result<(String, String, i32)> {
        let filename = format!("temp_{}.js", uuid::Uuid::new_v4());
        let file_path = self.temp_dir.join(&filename);

        tokio::fs::write(&file_path, code).await?;

        let output = Command::new("node")
            .arg(file_path.to_str().unwrap())
            .output()?;

        let _ = tokio::fs::remove_file(&file_path).await;

        Ok((
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
            output.status.code().unwrap_or(-1),
        ))
    }

    /// Execute TypeScript code
    async fn execute_typescript(&self, code: &str) -> Result<(String, String, i32)> {
        let filename = format!("temp_{}.ts", uuid::Uuid::new_v4());
        let js_filename = filename.replace(".ts", ".js");
        let file_path = self.temp_dir.join(&filename);
        let js_path = self.temp_dir.join(&js_filename);

        tokio::fs::write(&file_path, code).await?;

        // Compile TypeScript to JavaScript
        let compile_output = Command::new("tsc")
            .args(&[
                file_path.to_str().unwrap(),
                "--outDir",
                self.temp_dir.to_str().unwrap(),
            ])
            .output()?;

        if !compile_output.status.success() {
            let _ = tokio::fs::remove_file(&file_path).await;
            return Ok((
                String::new(),
                String::from_utf8_lossy(&compile_output.stderr).to_string(),
                compile_output.status.code().unwrap_or(-1),
            ));
        }

        // Execute the compiled JavaScript
        let run_output = Command::new("node")
            .arg(js_path.to_str().unwrap())
            .output()?;

        // Clean up
        let _ = tokio::fs::remove_file(&file_path).await;
        let _ = tokio::fs::remove_file(&js_path).await;

        Ok((
            String::from_utf8_lossy(&run_output.stdout).to_string(),
            String::from_utf8_lossy(&run_output.stderr).to_string(),
            run_output.status.code().unwrap_or(-1),
        ))
    }

    /// Execute Go code
    async fn execute_go(&self, code: &str) -> Result<(String, String, i32)> {
        let filename = format!("temp_{}.go", uuid::Uuid::new_v4());
        let file_path = self.temp_dir.join(&filename);

        tokio::fs::write(&file_path, code).await?;

        let output = Command::new("go")
            .args(&["run", file_path.to_str().unwrap()])
            .output()?;

        let _ = tokio::fs::remove_file(&file_path).await;

        Ok((
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
            output.status.code().unwrap_or(-1),
        ))
    }

    /// Execute C code
    async fn execute_c(&self, code: &str) -> Result<(String, String, i32)> {
        let filename = format!("temp_{}.c", uuid::Uuid::new_v4());
        let source_path = self.temp_dir.join(&filename);
        let binary_path = self.temp_dir.join(&filename.replace(".c", ""));

        tokio::fs::write(&source_path, code).await?;

        let compile_output = Command::new("gcc")
            .args(&[
                source_path.to_str().unwrap(),
                "-o",
                binary_path.to_str().unwrap(),
            ])
            .output()?;

        if !compile_output.status.success() {
            let _ = tokio::fs::remove_file(&source_path).await;
            return Ok((
                String::new(),
                String::from_utf8_lossy(&compile_output.stderr).to_string(),
                compile_output.status.code().unwrap_or(-1),
            ));
        }

        let run_output = Command::new(&binary_path).output()?;

        let _ = tokio::fs::remove_file(&source_path).await;
        let _ = tokio::fs::remove_file(&binary_path).await;

        Ok((
            String::from_utf8_lossy(&run_output.stdout).to_string(),
            String::from_utf8_lossy(&run_output.stderr).to_string(),
            run_output.status.code().unwrap_or(-1),
        ))
    }

    /// Execute C++ code
    async fn execute_cpp(&self, code: &str) -> Result<(String, String, i32)> {
        let filename = format!("temp_{}.cpp", uuid::Uuid::new_v4());
        let source_path = self.temp_dir.join(&filename);
        let binary_path = self.temp_dir.join(&filename.replace(".cpp", ""));

        tokio::fs::write(&source_path, code).await?;

        let compile_output = Command::new("g++")
            .args(&[
                source_path.to_str().unwrap(),
                "-o",
                binary_path.to_str().unwrap(),
            ])
            .output()?;

        if !compile_output.status.success() {
            let _ = tokio::fs::remove_file(&source_path).await;
            return Ok((
                String::new(),
                String::from_utf8_lossy(&compile_output.stderr).to_string(),
                compile_output.status.code().unwrap_or(-1),
            ));
        }

        let run_output = Command::new(&binary_path).output()?;

        let _ = tokio::fs::remove_file(&source_path).await;
        let _ = tokio::fs::remove_file(&binary_path).await;

        Ok((
            String::from_utf8_lossy(&run_output.stdout).to_string(),
            String::from_utf8_lossy(&run_output.stderr).to_string(),
            run_output.status.code().unwrap_or(-1),
        ))
    }

    /// Execute Java code
    async fn execute_java(&self, code: &str) -> Result<(String, String, i32)> {
        // Simple Java class extraction - assumes single class
        let class_name = extract_java_class_name(code).unwrap_or("TempClass".to_string());
        let filename = format!("{}.java", class_name);
        let file_path = self.temp_dir.join(&filename);

        tokio::fs::write(&file_path, code).await?;

        let compile_output = Command::new("javac")
            .arg(file_path.to_str().unwrap())
            .output()?;

        if !compile_output.status.success() {
            let _ = tokio::fs::remove_file(&file_path).await;
            return Ok((
                String::new(),
                String::from_utf8_lossy(&compile_output.stderr).to_string(),
                compile_output.status.code().unwrap_or(-1),
            ));
        }

        let run_output = Command::new("java")
            .args(&["-cp", self.temp_dir.to_str().unwrap(), &class_name])
            .output()?;

        let _ = tokio::fs::remove_file(&file_path).await;
        let _ = tokio::fs::remove_file(&self.temp_dir.join(format!("{}.class", class_name))).await;

        Ok((
            String::from_utf8_lossy(&run_output.stdout).to_string(),
            String::from_utf8_lossy(&run_output.stderr).to_string(),
            run_output.status.code().unwrap_or(-1),
        ))
    }

    /// Execute Bash code
    async fn execute_bash(&self, code: &str) -> Result<(String, String, i32)> {
        let output = Command::new("bash").arg("-c").arg(code).output()?;

        Ok((
            String::from_utf8_lossy(&output.stdout).to_string(),
            String::from_utf8_lossy(&output.stderr).to_string(),
            output.status.code().unwrap_or(-1),
        ))
    }

    /// Get information about available environments
    pub fn get_environments(&self) -> &HashMap<SupportedLanguage, RuntimeEnvironment> {
        &self.environments
    }

    /// Check if a language is available for execution
    pub fn is_language_available(&self, language: &SupportedLanguage) -> bool {
        self.environments
            .get(language)
            .map(|env| env.available)
            .unwrap_or(false)
    }
}

/// Extract Java class name from source code
fn extract_java_class_name(code: &str) -> Option<String> {
    use regex::Regex;
    let re = Regex::new(r"public\s+class\s+(\w+)").ok()?;
    let caps = re.captures(code)?;
    Some(caps.get(1)?.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_runtime_creation() {
        let runtime = PolyglotRuntime::new().await;
        assert!(runtime.is_ok());
    }

    #[tokio::test]
    async fn test_bash_execution() {
        let runtime = PolyglotRuntime::new().await.unwrap();
        if runtime.is_language_available(&SupportedLanguage::Bash) {
            let result = runtime
                .execute_code("echo 'Hello World'", SupportedLanguage::Bash)
                .await;
            assert!(result.is_ok());
            let exec_result = result.unwrap();
            assert_eq!(exec_result.exit_code, 0);
            assert!(exec_result.stdout.contains("Hello World"));
        }
    }

    #[test]
    fn test_java_class_extraction() {
        let code = "public class TestClass { public static void main(String[] args) {} }";
        assert_eq!(extract_java_class_name(code), Some("TestClass".to_string()));
    }
}
