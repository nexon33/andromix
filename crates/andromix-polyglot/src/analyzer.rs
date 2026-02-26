//! Language Analysis Engine for Polyglot Systems
//!
//! This module provides intelligent code analysis across multiple programming languages,
//! leveraging Tree-sitter for parsing and semantic understanding.

use crate::SupportedLanguage;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tree_sitter::{Language, Node, Parser, Query, QueryCursor, Tree};

/// Code analysis results
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisResult {
    pub language: SupportedLanguage,
    pub functions: Vec<FunctionInfo>,
    pub classes: Vec<ClassInfo>,
    pub variables: Vec<VariableInfo>,
    pub imports: Vec<ImportInfo>,
    pub complexity_score: f64,
    pub lines_of_code: usize,
    pub cyclomatic_complexity: usize,
}

/// Function information extracted from code
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunctionInfo {
    pub name: String,
    pub start_line: usize,
    pub end_line: usize,
    pub parameters: Vec<String>,
    pub return_type: Option<String>,
    pub visibility: Visibility,
    pub is_async: bool,
}

/// Class/struct information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassInfo {
    pub name: String,
    pub start_line: usize,
    pub end_line: usize,
    pub methods: Vec<String>,
    pub fields: Vec<String>,
    pub visibility: Visibility,
}

/// Variable information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariableInfo {
    pub name: String,
    pub var_type: Option<String>,
    pub line: usize,
    pub is_mutable: bool,
    pub scope: ScopeType,
}

/// Import/dependency information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportInfo {
    pub module: String,
    pub items: Vec<String>,
    pub alias: Option<String>,
    pub line: usize,
}

/// Code visibility modifiers
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Visibility {
    Public,
    Private,
    Protected,
    Internal,
    Package,
}

/// Variable scope types
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ScopeType {
    Global,
    Function,
    Block,
    Class,
    Module,
}

/// Multi-language code analyzer
pub struct PolyglotAnalyzer {
    parsers: HashMap<SupportedLanguage, Parser>,
    languages: HashMap<SupportedLanguage, Language>,
    queries: HashMap<SupportedLanguage, LanguageQueries>,
}

/// Tree-sitter queries for different language constructs
struct LanguageQueries {
    functions: Query,
    classes: Query,
    variables: Query,
    imports: Query,
}

impl PolyglotAnalyzer {
    /// Create a new polyglot analyzer
    pub fn new() -> Result<Self> {
        let mut analyzer = Self {
            parsers: HashMap::new(),
            languages: HashMap::new(),
            queries: HashMap::new(),
        };

        // Initialize supported languages
        analyzer.initialize_rust()?;
        analyzer.initialize_python()?;
        analyzer.initialize_javascript()?;

        Ok(analyzer)
    }

    /// Initialize Rust language support
    fn initialize_rust(&mut self) -> Result<()> {
        let language = tree_sitter_rust::language();
        let mut parser = Parser::new();
        parser
            .set_language(language)
            .context("Failed to set Rust language")?;

        // Rust-specific queries
        let function_query = Query::new(
            language,
            r#"
            (function_item
              name: (identifier) @function.name
              parameters: (parameters) @function.params)
        "#,
        )
        .context("Failed to create Rust function query")?;

        let class_query = Query::new(
            language,
            r#"
            (struct_item
              name: (type_identifier) @struct.name)
            (impl_item
              type: (type_identifier) @impl.type)
        "#,
        )
        .context("Failed to create Rust struct query")?;

        let variable_query = Query::new(
            language,
            r#"
            (let_declaration
              pattern: (identifier) @variable.name)
        "#,
        )
        .context("Failed to create Rust variable query")?;

        let import_query = Query::new(
            language,
            r#"
            (use_declaration
              argument: (scoped_use_list) @import.list)
        "#,
        )
        .context("Failed to create Rust import query")?;

        let queries = LanguageQueries {
            functions: function_query,
            classes: class_query,
            variables: variable_query,
            imports: import_query,
        };

        self.parsers.insert(SupportedLanguage::Rust, parser);
        self.languages.insert(SupportedLanguage::Rust, language);
        self.queries.insert(SupportedLanguage::Rust, queries);

        Ok(())
    }

    /// Initialize Python language support
    fn initialize_python(&mut self) -> Result<()> {
        let language = tree_sitter_python::language();
        let mut parser = Parser::new();
        parser
            .set_language(language)
            .context("Failed to set Python language")?;

        // Python-specific queries
        let function_query = Query::new(
            language,
            r#"
            (function_definition
              name: (identifier) @function.name
              parameters: (parameters) @function.params)
        "#,
        )
        .context("Failed to create Python function query")?;

        let class_query = Query::new(
            language,
            r#"
            (class_definition
              name: (identifier) @class.name)
        "#,
        )
        .context("Failed to create Python class query")?;

        let variable_query = Query::new(
            language,
            r#"
            (assignment
              left: (identifier) @variable.name)
        "#,
        )
        .context("Failed to create Python variable query")?;

        let import_query = Query::new(
            language,
            r#"
            (import_statement
              name: (dotted_name) @import.name)
            (import_from_statement
              module_name: (dotted_name) @import.from)
        "#,
        )
        .context("Failed to create Python import query")?;

        let queries = LanguageQueries {
            functions: function_query,
            classes: class_query,
            variables: variable_query,
            imports: import_query,
        };

        self.parsers.insert(SupportedLanguage::Python, parser);
        self.languages.insert(SupportedLanguage::Python, language);
        self.queries.insert(SupportedLanguage::Python, queries);

        Ok(())
    }

    /// Initialize JavaScript language support
    fn initialize_javascript(&mut self) -> Result<()> {
        let language = tree_sitter_javascript::language();
        let mut parser = Parser::new();
        parser
            .set_language(language)
            .context("Failed to set JavaScript language")?;

        // JavaScript-specific queries
        let function_query = Query::new(
            language,
            r#"
            (function_declaration
              name: (identifier) @function.name
              parameters: (formal_parameters) @function.params)
            (arrow_function
              parameters: (formal_parameters) @function.params)
        "#,
        )
        .context("Failed to create JavaScript function query")?;

        let class_query = Query::new(
            language,
            r#"
            (class_declaration
              name: (identifier) @class.name)
        "#,
        )
        .context("Failed to create JavaScript class query")?;

        let variable_query = Query::new(
            language,
            r#"
            (variable_declarator
              name: (identifier) @variable.name)
        "#,
        )
        .context("Failed to create JavaScript variable query")?;

        let import_query = Query::new(
            language,
            r#"
            (import_statement
              source: (string) @import.source)
        "#,
        )
        .context("Failed to create JavaScript import query")?;

        let queries = LanguageQueries {
            functions: function_query,
            classes: class_query,
            variables: variable_query,
            imports: import_query,
        };

        self.parsers.insert(SupportedLanguage::JavaScript, parser);
        self.languages
            .insert(SupportedLanguage::JavaScript, language);
        self.queries.insert(SupportedLanguage::JavaScript, queries);

        Ok(())
    }

    /// Analyze code in the specified language
    pub fn analyze_code(
        &mut self,
        code: &str,
        language: SupportedLanguage,
    ) -> Result<AnalysisResult> {
        let parser = self
            .parsers
            .get_mut(&language)
            .context("Unsupported language for analysis")?;

        let tree = parser.parse(code, None).context("Failed to parse code")?;

        let root_node = tree.root_node();

        // Extract different code elements
        let functions = self.extract_functions(&tree, code, &language)?;
        let classes = self.extract_classes(&tree, code, &language)?;
        let variables = self.extract_variables(&tree, code, &language)?;
        let imports = self.extract_imports(&tree, code, &language)?;

        // Calculate metrics
        let lines_of_code = code.lines().count();
        let complexity_score = self.calculate_complexity_score(&functions, &classes);
        let cyclomatic_complexity = self.calculate_cyclomatic_complexity(&root_node, code);

        Ok(AnalysisResult {
            language,
            functions,
            classes,
            variables,
            imports,
            complexity_score,
            lines_of_code,
            cyclomatic_complexity,
        })
    }

    /// Extract function information from the syntax tree
    fn extract_functions(
        &self,
        tree: &Tree,
        code: &str,
        language: &SupportedLanguage,
    ) -> Result<Vec<FunctionInfo>> {
        let query = &self
            .queries
            .get(language)
            .context("No queries for language")?
            .functions;
        let mut cursor = QueryCursor::new();
        let matches = cursor.matches(query, tree.root_node(), code.as_bytes());

        let mut functions = Vec::new();
        for query_match in matches {
            let mut function_info = FunctionInfo {
                name: String::new(),
                start_line: 0,
                end_line: 0,
                parameters: Vec::new(),
                return_type: None,
                visibility: Visibility::Public,
                is_async: false,
            };

            for capture in query_match.captures {
                let node = capture.node;
                let text = node.utf8_text(code.as_bytes()).unwrap_or("");

                match capture.index {
                    0 => {
                        // function name
                        function_info.name = text.to_string();
                        function_info.start_line = node.start_position().row + 1;
                        function_info.end_line = node.end_position().row + 1;
                    }
                    1 => {
                        // parameters
                        function_info.parameters = self.parse_parameters(text, language);
                    }
                    _ => {}
                }
            }

            if !function_info.name.is_empty() {
                functions.push(function_info);
            }
        }

        Ok(functions)
    }

    /// Extract class/struct information
    fn extract_classes(
        &self,
        tree: &Tree,
        code: &str,
        language: &SupportedLanguage,
    ) -> Result<Vec<ClassInfo>> {
        let query = &self
            .queries
            .get(language)
            .context("No queries for language")?
            .classes;
        let mut cursor = QueryCursor::new();
        let matches = cursor.matches(query, tree.root_node(), code.as_bytes());

        let mut classes = Vec::new();
        for query_match in matches {
            let mut class_info = ClassInfo {
                name: String::new(),
                start_line: 0,
                end_line: 0,
                methods: Vec::new(),
                fields: Vec::new(),
                visibility: Visibility::Public,
            };

            for capture in query_match.captures {
                let node = capture.node;
                let text = node.utf8_text(code.as_bytes()).unwrap_or("");

                // Extract class name
                class_info.name = text.to_string();
                class_info.start_line = node.start_position().row + 1;
                class_info.end_line = node.end_position().row + 1;
            }

            if !class_info.name.is_empty() {
                classes.push(class_info);
            }
        }

        Ok(classes)
    }

    /// Extract variable information
    fn extract_variables(
        &self,
        tree: &Tree,
        code: &str,
        language: &SupportedLanguage,
    ) -> Result<Vec<VariableInfo>> {
        let query = &self
            .queries
            .get(language)
            .context("No queries for language")?
            .variables;
        let mut cursor = QueryCursor::new();
        let matches = cursor.matches(query, tree.root_node(), code.as_bytes());

        let mut variables = Vec::new();
        for query_match in matches {
            for capture in query_match.captures {
                let node = capture.node;
                let text = node.utf8_text(code.as_bytes()).unwrap_or("");

                let variable_info = VariableInfo {
                    name: text.to_string(),
                    var_type: None,
                    line: node.start_position().row + 1,
                    is_mutable: self.is_mutable_variable(&node, language),
                    scope: ScopeType::Function, // Simplified for now
                };

                variables.push(variable_info);
            }
        }

        Ok(variables)
    }

    /// Extract import information
    fn extract_imports(
        &self,
        tree: &Tree,
        code: &str,
        language: &SupportedLanguage,
    ) -> Result<Vec<ImportInfo>> {
        let query = &self
            .queries
            .get(language)
            .context("No queries for language")?
            .imports;
        let mut cursor = QueryCursor::new();
        let matches = cursor.matches(query, tree.root_node(), code.as_bytes());

        let mut imports = Vec::new();
        for query_match in matches {
            for capture in query_match.captures {
                let node = capture.node;
                let text = node.utf8_text(code.as_bytes()).unwrap_or("");

                let import_info = ImportInfo {
                    module: text.to_string(),
                    items: Vec::new(),
                    alias: None,
                    line: node.start_position().row + 1,
                };

                imports.push(import_info);
            }
        }

        Ok(imports)
    }

    /// Parse function parameters based on language
    fn parse_parameters(&self, params_text: &str, language: &SupportedLanguage) -> Vec<String> {
        match language {
            SupportedLanguage::Rust => params_text
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
            SupportedLanguage::Python => params_text
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
            SupportedLanguage::JavaScript => params_text
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Check if a variable is mutable based on language semantics
    fn is_mutable_variable(&self, node: &Node, language: &SupportedLanguage) -> bool {
        match language {
            SupportedLanguage::Rust => {
                // In Rust, check for 'mut' keyword
                node.to_sexp().contains("mut")
            }
            SupportedLanguage::Python => true, // Python variables are mutable by default
            SupportedLanguage::JavaScript => {
                // Check for let/var vs const
                !node.to_sexp().contains("const")
            }
            _ => true,
        }
    }

    /// Calculate complexity score based on code structure
    fn calculate_complexity_score(&self, functions: &[FunctionInfo], classes: &[ClassInfo]) -> f64 {
        let function_complexity = functions.len() as f64 * 1.0;
        let class_complexity = classes.len() as f64 * 2.0;
        let param_complexity =
            functions.iter().map(|f| f.parameters.len()).sum::<usize>() as f64 * 0.5;

        function_complexity + class_complexity + param_complexity
    }

    /// Calculate cyclomatic complexity
    fn calculate_cyclomatic_complexity(&self, node: &Node, _code: &str) -> usize {
        let mut complexity = 1; // Base complexity

        // Count decision points (if, while, for, match, etc.)
        let sexp = node.to_sexp();
        complexity += sexp.matches("if_expression").count();
        complexity += sexp.matches("while_expression").count();
        complexity += sexp.matches("for_expression").count();
        complexity += sexp.matches("match_expression").count();
        complexity += sexp.matches("loop_expression").count();

        complexity
    }

    /// Get supported languages
    pub fn supported_languages(&self) -> Vec<SupportedLanguage> {
        self.parsers.keys().cloned().collect()
    }
}

/// Auto-detect programming language from code content
pub fn detect_language(code: &str, filename: Option<&str>) -> SupportedLanguage {
    // First try to detect by file extension
    if let Some(name) = filename {
        if name.ends_with(".rs") {
            return SupportedLanguage::Rust;
        }
        if name.ends_with(".py") {
            return SupportedLanguage::Python;
        }
        if name.ends_with(".js") || name.ends_with(".mjs") {
            return SupportedLanguage::JavaScript;
        }
        if name.ends_with(".ts") {
            return SupportedLanguage::TypeScript;
        }
        if name.ends_with(".go") {
            return SupportedLanguage::Go;
        }
        if name.ends_with(".c") {
            return SupportedLanguage::C;
        }
        if name.ends_with(".cpp") || name.ends_with(".cc") {
            return SupportedLanguage::Cpp;
        }
        if name.ends_with(".java") {
            return SupportedLanguage::Java;
        }
        if name.ends_with(".cs") {
            return SupportedLanguage::CSharp;
        }
        if name.ends_with(".sh") {
            return SupportedLanguage::Bash;
        }
        if name.ends_with(".json") {
            return SupportedLanguage::Json;
        }
        if name.ends_with(".yaml") || name.ends_with(".yml") {
            return SupportedLanguage::Yaml;
        }
        if name.ends_with(".toml") {
            return SupportedLanguage::Toml;
        }
    }

    // Fall back to content-based detection
    if code.contains("fn main()") || code.contains("use std::") || code.contains("pub fn") {
        return SupportedLanguage::Rust;
    }
    if code.contains("def ") || code.contains("import ") || code.contains("from ") {
        return SupportedLanguage::Python;
    }
    if code.contains("function ") || code.contains("const ") || code.contains("=>") {
        return SupportedLanguage::JavaScript;
    }

    // Default fallback
    SupportedLanguage::Rust
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_analyzer_creation() {
        let analyzer = PolyglotAnalyzer::new();
        assert!(analyzer.is_ok());
    }

    #[test]
    fn test_language_detection() {
        assert_eq!(
            detect_language("fn main() {}", None),
            SupportedLanguage::Rust
        );
        assert_eq!(
            detect_language("def hello():", None),
            SupportedLanguage::Python
        );
        assert_eq!(
            detect_language("function test() {}", None),
            SupportedLanguage::JavaScript
        );
    }

    #[test]
    fn test_rust_analysis() {
        let mut analyzer = PolyglotAnalyzer::new().unwrap();
        let code = r#"
            fn main() {
                println!("Hello, world!");
            }
            
            pub fn test_function(x: i32, y: String) -> bool {
                x > 0 && !y.is_empty()
            }
        "#;

        let result = analyzer.analyze_code(code, SupportedLanguage::Rust);
        assert!(result.is_ok());
        let analysis = result.unwrap();
        assert_eq!(analysis.language, SupportedLanguage::Rust);
        assert!(!analysis.functions.is_empty());
    }
}
