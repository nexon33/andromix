use andromix_tools::zk_redaction::{demonstrate_zk_onion_redaction, ZkRedactionEngine};
use tokio;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    println!("🧅🔒 Advanced Zero-Knowledge Redaction Demo\n");

    // Show the system architecture
    demonstrate_zk_onion_redaction();

    // Demo actual redaction process
    println!("\n=== Live Redaction Demo ===");

    let engine = ZkRedactionEngine::new_onion_system();

    let sensitive_content = r#"
Here's our production setup:
- Database: postgresql://admin:supersecret123@db.internal.company.com:5432/production
- API Key: sk-1234567890abcdef1234567890abcdef
- Stripe Secret: sk_live_51234567890abcdef
- Admin Email: ceo@company.com
- Customer List: Contains 50,000 customer records with SSNs
- Proprietary Algorithm: Our secret sauce for user engagement
  uses a unique ML model trained on competitor analysis
- Security Vulnerability: Found XSS in user profile page (unreported)
- Financial Data: Q4 revenue projection is $2.3M
- Personal Health Info: Employee health records in /var/health/
- Legal: Attorney-client privileged document regarding patent lawsuit
"#;

    println!("📄 Original Content (truncated for demo):");
    println!(
        "{}",
        &sensitive_content[0..200.min(sensitive_content.len())]
    );
    println!("...\n");

    match engine
        .process_onion_redaction(sensitive_content, "file:production_config.txt")
        .await
    {
        Ok(result) => {
            println!("🛡️  After ZK Onion Redaction:");
            println!("{}\n", result.redacted_content);

            println!("📊 Redaction Analysis:");
            println!("  Layers applied: {:?}", result.applied_layers);
            println!("  ZK proofs generated: {}", result.proofs.len());
            println!("  Content extractions: {}", result.extraction_refs.len());

            if !result.proofs.is_empty() {
                println!("\n🔐 Zero-Knowledge Proofs:");
                for (i, proof) in result.proofs.iter().take(3).enumerate() {
                    println!("  Proof {}: {}", i + 1, proof.public_statement);
                    println!("    Layer: {}, Category: {:?}", proof.layer, proof.category);
                    println!(
                        "    Verified: {}",
                        proof.verification_info.verification_status
                    );
                }
            }

            if !result.extraction_refs.is_empty() {
                println!("\n🏦 Secure Extractions:");
                for extraction in &result.extraction_refs {
                    println!(
                        "  Ref: {} -> {}",
                        &extraction.ref_id[0..8],
                        extraction.vault_location
                    );
                    println!("    Policy: {}", extraction.access_policy);
                }
            }
        }
        Err(e) => {
            eprintln!("❌ Redaction failed: {}", e);
        }
    }

    println!("\n🎯 **The Two Key Insights:**");
    println!("1. 🤖 **LLM-Powered Semantic Understanding**:");
    println!("   - Regex can't understand 'proprietary algorithm' or 'attorney-client privilege'");
    println!("   - LLM can perform deep semantic analysis of sensitivity");
    println!("   - Context-aware: knows difference between example code and real credentials");
    println!();
    println!("2. 🔐 **Zero-Knowledge Proofs Enable Auditability**:");
    println!("   - Auditors can verify redaction was complete WITHOUT seeing original data");
    println!("   - Cryptographic proof that all sensitivity layers were properly applied");
    println!("   - Compliance teams can validate security without privacy breach");
    println!();
    println!("🧅 **Onion Architecture**: Each layer peels away more sophisticated threats");
    println!("   Layer 1: Obvious patterns (API keys, emails)");
    println!("   Layer 2: Semantic business secrets");
    println!("   Layer 3: Legal/classified content");
    println!("   Layer 4: Final verification sweep");
    println!();
    println!("🚀 **Result**: The main LLM gets clean, safe content + cryptographic");
    println!("   proof that security was properly applied. Best of both worlds!");

    Ok(())
}
