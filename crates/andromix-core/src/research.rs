use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedFragment {
    pub claim: String,
    pub sources: Vec<String>,
    pub model_id: String,
    pub proof: FragmentProof,
    pub energy_cost_kwh: f64,
    pub timestamp: u64,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragmentProof {
    pub query_hash: String,
    pub tool_call_hashes: Vec<String>,
    pub result_hash: String,
    pub commitment: String,
}

impl VerifiedFragment {
    pub fn verify(&self) -> bool {
        // Simple hash-based verification for now
        // In a full ZK implementation, this would verify a SNARK
        let mut hasher = sha2::Sha256::new();
        use sha2::Digest;

        hasher.update(&self.proof.query_hash);
        for h in &self.proof.tool_call_hashes {
            hasher.update(h);
        }
        hasher.update(&self.proof.result_hash);

        let expected = format!("{:x}", hasher.finalize());
        self.proof.commitment == expected
    }
}

pub struct FragmentCache {
    fragments: HashMap<String, Vec<VerifiedFragment>>,
}

impl Default for FragmentCache {
    fn default() -> Self {
        Self::new()
    }
}

impl FragmentCache {
    pub fn new() -> Self {
        Self {
            fragments: HashMap::new(),
        }
    }

    pub fn add(&mut self, query: String, fragment: VerifiedFragment) {
        self.fragments.entry(query).or_default().push(fragment);
    }

    pub fn find_relevant(&self, query: &str) -> Option<&VerifiedFragment> {
        // Basic exact match for now, could use embeddings later
        self.fragments.get(query).and_then(|v| v.first())
    }
}
