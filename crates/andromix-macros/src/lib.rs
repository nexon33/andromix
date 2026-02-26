use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::parse_macro_input;

/// js! macro for embedding JavaScript code in Rust using nexon33/polyglot
///
/// Generates code that invokes the polyglot integration at runtime.
/// The calling crate must depend on `andromix-core`, `tokio`, and `serde_json`.
///
/// Example:
/// ```rust
/// let result = js!("function add(a, b) { return a + b; } add(5, 3)");
/// ```
#[proc_macro]
pub fn js(input: TokenStream) -> TokenStream {
    let js_code = parse_macro_input!(input as syn::LitStr);

    let expanded = quote! {
        {
            use andromix_core::polyglot_integration::PolyglotIntegration;
            use std::path::PathBuf;

            thread_local! {
                static POLYGLOT_JS: std::cell::RefCell<Option<PolyglotIntegration>> =
                    std::cell::RefCell::new(None);
            }

            POLYGLOT_JS.with(|cell| {
                let mut opt = cell.borrow_mut();

                if opt.is_none() {
                    let binary_path = std::env::var("POLYGLOT_BIN")
                        .map(PathBuf::from)
                        .unwrap_or_else(|_| PathBuf::from("./external/polyglot/target/release/polyglot"));
                    *opt = Some(PolyglotIntegration::new(binary_path));
                }

                let polyglot = opt.as_ref().unwrap();

                let result = tokio::runtime::Handle::current().block_on(async {
                    polyglot.execute_js_macro(#js_code).await
                });

                match result {
                    Ok(value) => value,
                    Err(e) => {
                        eprintln!("JavaScript execution error: {}", e);
                        serde_json::Value::Null
                    }
                }
            })
        }
    };

    TokenStream::from(expanded)
}

/// py! macro for embedding Python code in Rust using nexon33/polyglot
///
/// Example:
/// ```rust
/// let result = py!("def fib(n):\n    return n if n <= 1 else fib(n-1) + fib(n-2)\nfib(10)");
/// ```
#[proc_macro]
pub fn py(input: TokenStream) -> TokenStream {
    let py_code = parse_macro_input!(input as syn::LitStr);

    let expanded = quote! {
        {
            use andromix_core::polyglot_integration::PolyglotIntegration;
            use std::path::PathBuf;

            thread_local! {
                static POLYGLOT_PY: std::cell::RefCell<Option<PolyglotIntegration>> =
                    std::cell::RefCell::new(None);
            }

            POLYGLOT_PY.with(|cell| {
                let mut opt = cell.borrow_mut();

                if opt.is_none() {
                    let binary_path = std::env::var("POLYGLOT_BIN")
                        .map(PathBuf::from)
                        .unwrap_or_else(|_| PathBuf::from("./external/polyglot/target/release/polyglot"));
                    *opt = Some(PolyglotIntegration::new(binary_path));
                }

                let polyglot = opt.as_ref().unwrap();

                let result = tokio::runtime::Handle::current().block_on(async {
                    polyglot.execute_py_macro(#py_code).await
                });

                match result {
                    Ok(value) => value,
                    Err(e) => {
                        eprintln!("Python execution error: {}", e);
                        serde_json::Value::Null
                    }
                }
            })
        }
    };

    TokenStream::from(expanded)
}

/// #[poly_bridge] attribute macro for generating type-safe cross-language wrappers
///
/// Generates serde-based JSON conversion for structs to enable cross-language interop.
///
/// Example:
/// ```rust
/// #[poly_bridge(javascript = "MyClass", python = "MyClass")]
/// struct MyData {
///     name: String,
///     value: i32,
/// }
/// ```
#[proc_macro_attribute]
pub fn poly_bridge(args: TokenStream, input: TokenStream) -> TokenStream {
    let args_tokens = TokenStream2::from(args);
    let input_item = parse_macro_input!(input as syn::Item);

    let bridge_specs = parse_bridge_args(args_tokens);

    let expanded = match input_item {
        syn::Item::Struct(ref item_struct) => {
            let struct_name = &item_struct.ident;

            let mut trait_impls = TokenStream2::new();
            for spec in &bridge_specs {
                let trait_name = syn::Ident::new(
                    &format!("{}{}Bridge", struct_name, capitalize(&spec.language)),
                    Span::call_site(),
                );
                let target = &spec.target_type;

                trait_impls.extend(quote! {
                    pub trait #trait_name {
                        fn to_foreign_json(&self) -> serde_json::Value;
                    }

                    impl #trait_name for #struct_name {
                        fn to_foreign_json(&self) -> serde_json::Value {
                            serde_json::json!({
                                "_type": #target,
                                "_language": stringify!(#trait_name),
                                "data": serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
                            })
                        }
                    }
                });
            }

            let orig = quote! { #item_struct };
            quote! {
                #[derive(serde::Serialize, serde::Deserialize)]
                #orig

                #trait_impls
            }
        }
        syn::Item::Enum(ref item_enum) => {
            quote! {
                #[derive(serde::Serialize, serde::Deserialize)]
                #item_enum
            }
        }
        syn::Item::Trait(ref item_trait) => {
            quote! { #item_trait }
        }
        _ => {
            return syn::Error::new(
                Span::call_site(),
                "poly_bridge can only be applied to structs, enums, or traits",
            )
            .to_compile_error()
            .into();
        }
    };

    TokenStream::from(expanded)
}

#[derive(Debug, Clone)]
struct BridgeSpec {
    language: String,
    target_type: String,
}

fn parse_bridge_args(args: TokenStream2) -> Vec<BridgeSpec> {
    let args_str = args.to_string();
    let mut specs = Vec::new();

    for assignment in args_str.split(',') {
        let parts: Vec<&str> = assignment.split('=').collect();
        if parts.len() == 2 {
            let language = parts[0].trim().to_string();
            let target_type = parts[1].trim().trim_matches('"').to_string();
            specs.push(BridgeSpec {
                language,
                target_type,
            });
        }
    }

    specs
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bridge_arg_parsing() {
        let args = quote! { javascript = "MyClass", python = "MyClass" };
        let specs = parse_bridge_args(args);

        assert_eq!(specs.len(), 2);
        assert_eq!(specs[0].language, "javascript");
        assert_eq!(specs[0].target_type, "MyClass");
    }
}
