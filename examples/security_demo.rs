use andromix_tools::redaction::RedactionMiddleware;
use andromix_tools::security_architecture::demonstrate_security_layers;

fn main() {
    println!("🔒 Andromix Security Architecture Demonstration\n");

    // Show the multi-layer security architecture
    demonstrate_security_layers();
    println!();

    // Demonstrate redaction middleware in action
    println!("=== Redaction Middleware Demo ===");

    let middleware = RedactionMiddleware::with_default_policies();

    // Test sensitive configuration content
    let config_content = r#"
# Database configuration
DATABASE_URL=postgresql://user:password@localhost:5432/mydb
API_KEY=sk-1234567890abcdef1234567890abcdef
STRIPE_SECRET=SK_TEST_PLACEHOLDER
ADMIN_EMAIL=admin@company.com
DEBUG=true
    "#;

    println!("\n📄 Original content (config.env):");
    println!("{}", config_content);

    println!("🛡️ After redaction middleware:");
    let result = middleware.filter_content(config_content, "Read", Some("config.env"));
    println!("{}", result.content);

    if result.redacted {
        println!("\n✅ Applied redaction rules:");
        for rule in &result.applied_rules {
            println!(
                "  • {}: {} matches ({:?})",
                rule.rule_description, rule.matches, rule.severity
            );
        }
    }

    // Test private code blocks
    let code_content = r#"
pub fn public_function() {
    println!("This is safe to share");
}

#[verified(private)]
fn secret_algorithm() {
    let api_key = "sk-secret-internal-key";
    // Proprietary algorithm here
}
#[/verified]

fn another_public_function() {
    println!("Also public");
}
    "#;

    println!("\n📄 Original code (main.rs):");
    println!("{}", code_content);

    println!("🛡️ After redaction middleware:");
    let result = middleware.filter_content(code_content, "Read", Some("main.rs"));
    println!("{}", result.content);

    if result.redacted {
        println!("\n✅ Applied redaction rules:");
        for rule in &result.applied_rules {
            println!(
                "  • {}: {} matches ({:?})",
                rule.rule_description, rule.matches, rule.severity
            );
        }
    }

    // Show statistics
    let stats = middleware.get_stats();
    println!("\n📊 Middleware Statistics:");
    println!("  • Total policies: {}", stats.total_policies);
    println!("  • Enabled policies: {}", stats.enabled_policies);
    println!("  • Active rules: {}", stats.total_rules);
    println!("  • Severity breakdown:");
    for (severity, count) in &stats.severity_breakdown {
        println!("    - {}: {}", severity, count);
    }

    println!("\n🎯 Key Security Concept:");
    println!("The agent NEVER sees the raw sensitive content.");
    println!("All filtering happens at the tool execution boundary,");
    println!("before content reaches the language model.");
    println!();
    println!("Combined with hardware isolation (Faraday boxes),");
    println!("this creates true defense-in-depth security.");
}
