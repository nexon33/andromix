use std::path::PathBuf;
use std::net::TcpListener;

#[derive(Debug, Clone)]
pub struct LlamaConfig {
    pub model_path: PathBuf,
    pub server_binary: PathBuf,
    pub port: u16,
    pub threads: usize,
    pub ctx_size: usize,
    pub batch_size: usize,
    pub ubatch_size: usize,
    pub parallel_slots: usize,
    pub draft_model: Option<PathBuf>,
    pub cpu_range: Option<String>,
    pub flash_attn: bool,
}

impl Default for LlamaConfig {
    fn default() -> Self {
        Self {
            model_path: PathBuf::new(),
            server_binary: PathBuf::new(),
            port: 0,
            threads: 6,
            ctx_size: 131072,
            batch_size: 512,
            ubatch_size: 128,
            parallel_slots: 2,
            draft_model: None,
            cpu_range: Some("2-7".to_string()),
            flash_attn: true,
        }
    }
}

impl LlamaConfig {
    /// Auto-discover model and server binary on this system.
    pub fn discover() -> Result<Self, String> {
        let mut config = Self::default();
        config.model_path = find_model().ok_or("No GGUF model found")?;
        config.server_binary = find_server_binary().ok_or("No llama-server binary found")?;
        config.port = find_free_port().ok_or("No free port available")?;
        Ok(config)
    }

    /// Build command-line arguments for llama-server.
    pub fn to_server_args(&self) -> Vec<String> {
        let mut args = vec![
            "-m".to_string(), self.model_path.to_string_lossy().to_string(),
            "--host".to_string(), "127.0.0.1".to_string(),
            "--port".to_string(), self.port.to_string(),
            "-c".to_string(), self.ctx_size.to_string(),
            "-t".to_string(), self.threads.to_string(),
            "-np".to_string(), self.parallel_slots.to_string(),
            "-b".to_string(), self.batch_size.to_string(),
            "-ub".to_string(), self.ubatch_size.to_string(),
            "--cont-batching".to_string(),
        ];

        if self.flash_attn {
            args.extend(["--flash-attn".to_string(), "on".to_string()]);
        }

        if let Some(ref range) = self.cpu_range {
            args.extend(["-Cr".to_string(), range.clone(), "--cpu-strict".to_string(), "1".to_string()]);
        }

        if let Some(ref draft) = self.draft_model {
            args.extend(["-md".to_string(), draft.to_string_lossy().to_string()]);
        }

        args
    }
}

fn find_model() -> Option<PathBuf> {
    let home = dirs::home_dir()?;

    // 1. Symlink at ~/nb3b.gguf
    let symlink = home.join("nb3b.gguf");
    if symlink.exists() {
        return Some(symlink);
    }

    // 2. Huggingface cache: i1-Q4_0 (best decode performance)
    let hf_cache = home.join(".cache/huggingface/hub");
    if hf_cache.exists() {
        // Prefer i1-Q4_0 (imatrix quantized, best speed/quality)
        let i1_pattern = "models--mradermacher--Nanbeige4.1-3B-i1-GGUF";
        if let Ok(entries) = std::fs::read_dir(hf_cache.join(i1_pattern).join("snapshots")) {
            for entry in entries.flatten() {
                let gguf = entry.path().join("Nanbeige4.1-3B.i1-Q4_0.gguf");
                if gguf.exists() {
                    return Some(gguf);
                }
            }
        }
        // Fall back to Q4_K_M
        let q4km_pattern = "models--mradermacher--Nanbeige4.1-3B-GGUF";
        if let Ok(entries) = std::fs::read_dir(hf_cache.join(q4km_pattern).join("snapshots")) {
            for entry in entries.flatten() {
                let gguf = entry.path().join("Nanbeige4.1-3B.Q4_K_M.gguf");
                if gguf.exists() {
                    return Some(gguf);
                }
            }
        }
    }

    // 3. andromix/models/
    let models_dir = home.join("andromix/models");
    if models_dir.exists() {
        if let Ok(entries) = std::fs::read_dir(&models_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().map(|e| e == "gguf").unwrap_or(false) {
                    return Some(path);
                }
            }
        }
    }

    None
}

fn find_server_binary() -> Option<PathBuf> {
    let home = dirs::home_dir()?;
    let llama_dir = home.join("andromix/llama.cpp");

    // Check build directories in priority order
    for build_dir in &["build_cpu", "build_opencl", "build_vulkan", "build"] {
        let binary = llama_dir.join(build_dir).join("bin/llama-server");
        if binary.exists() {
            return Some(binary);
        }
    }

    // Check PATH
    if let Ok(path) = which::which("llama-server") {
        return Some(path);
    }

    None
}

fn find_free_port() -> Option<u16> {
    // Bind to port 0, OS assigns a free port, then we close it
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    drop(listener);
    Some(port)
}
