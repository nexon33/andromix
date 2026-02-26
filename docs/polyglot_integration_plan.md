# Polyglot Integration Plan

## Objective
Integrate the existing polyglot runtime from `github.com/nexon33/polyglot` into Andromix instead of building from scratch.

## Integration Steps

### 1. Repository Integration
```bash
# Add polyglot as a git subtree or submodule
git subtree add --prefix=external/polyglot https://github.com/nexon33/polyglot.git main

# Or as a Cargo dependency if published
[dependencies]
polyglot = { git = "https://github.com/nexon33/polyglot.git" }
```

### 2. Andromix-Polyglot Bridge
Instead of my custom `polyglot_runtime.rs`, create a bridge layer:

```rust
// crates/andromix-core/src/polyglot_bridge.rs
use polyglot::{Runtime, Language, Value};  // From nexon33/polyglot

pub struct AndromixPolyglotBridge {
    runtime: Runtime,
    agent_contexts: HashMap<String, AgentContext>,
}

impl AndromixPolyglotBridge {
    pub async fn execute_js_macro(&mut self, code: &str) -> Result<Value> {
        self.runtime.execute(Language::JavaScript, code).await
    }

    pub async fn execute_py_macro(&mut self, code: &str) -> Result<Value> {
        self.runtime.execute(Language::Python, code).await
    }
}
```

### 3. Macro Integration
Update `andromix-macros` to use the real polyglot runtime:

```rust
#[proc_macro]
pub fn js(input: TokenStream) -> TokenStream {
    let js_code = parse_macro_input!(input as LitStr);

    quote! {
        {
            use andromix_core::polyglot_bridge::AndromixPolyglotBridge;

            POLYGLOT_BRIDGE.with(|bridge| {
                bridge.borrow_mut().execute_js_macro(#js_code).await
            })
        }
    }
}
```

### 4. Multi-Sandbox Integration
Leverage polyglot's existing sandbox capabilities:

- Replace my `MultiSandboxOrchestrator` with polyglot's native sandbox system
- Use polyglot's interlocked folder synchronization
- Integrate polyglot's operational transformation engine

### 5. Agent Teams Integration
Connect Agent Teams with polyglot contexts:

```rust
impl AgentTeam {
    pub async fn create_polyglot_context(&mut self, languages: Vec<Language>) -> Result<String> {
        let context = self.polyglot_bridge.create_context(languages).await?;

        // Associate context with team
        self.polyglot_contexts.insert(context.id.clone(), context);
        Ok(context.id)
    }
}
```

## Benefits of Using Existing Polyglot

1. **Mature Implementation**: Proven js!/py! macro system
2. **Better Performance**: Optimized interpreters and runtimes
3. **More Languages**: Likely supports Go, TypeScript, etc.
4. **Real Interlocked Folders**: Actual operational transformation
5. **Production Ready**: Battle-tested in real projects

## Current Status
- ✅ Created foundation and bridge architecture
- 🔄 PIVOT: Do NOT use nexon33/polyglot for LLM inference layer (CPU-bound bottleneck).
- 🔄 Use candle (Rust) with Vulkan/QNN for Snapdragon 8 Elite acceleration instead.
- ⏳ Keep polyglot for high-level scripting and cross-language logic macros.
- ⏳ Update macros to use real polyglot runtime for non-inference tasks.
- ⏳ Integrate with Agent Teams and Code Mode

## Next Steps
1. Clone and analyze `github.com/nexon33/polyglot`
2. Replace my polyglot_runtime.rs with bridge to real implementation
3. Update macros to call real js!/py! functionality
4. Test integration with Agent Teams and encrypted datacenter