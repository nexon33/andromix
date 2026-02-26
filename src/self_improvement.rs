use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Self-improvement tracking system
/// Records what Andromix improves about itself to prevent feature creep
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SelfImprovementTracker {
    pub version: String,
    pub improvements: Vec<Improvement>,
    pub metrics: PerformanceMetrics,
    pub focus_areas: Vec<FocusArea>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Improvement {
    pub id: String,
    pub timestamp: u64,
    pub category: ImprovementCategory,
    pub description: String,
    pub motivation: String,
    pub impact: Impact,
    pub implementation_time_hours: f32,
    pub measured_improvement: Option<MeasuredResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ImprovementCategory {
    /// Core reliability improvements
    Reliability,
    /// Performance optimizations  
    Performance,
    /// Security hardening
    Security,
    /// Code maintainability
    Maintainability,
    /// Error handling improvements
    ErrorHandling,
    /// User experience enhancements
    UserExperience,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Impact {
    pub severity: ImpactLevel,
    pub affected_components: Vec<String>,
    pub backwards_compatible: bool,
    pub user_visible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ImpactLevel {
    Critical, // Prevents crashes/data loss
    High,     // Significant improvement
    Medium,   // Noticeable improvement
    Low,      // Minor enhancement
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeasuredResult {
    pub metric_name: String,
    pub before_value: f64,
    pub after_value: f64,
    pub unit: String,
    pub improvement_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceMetrics {
    pub startup_time_ms: f64,
    pub memory_usage_mb: f64,
    pub crash_count_24h: u32,
    pub session_restore_success_rate: f64,
    pub tool_execution_avg_ms: HashMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusArea {
    pub name: String,
    pub priority: Priority,
    pub target_completion: String,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Priority {
    Critical,   // Must fix immediately
    High,       // Next sprint
    Medium,     // This month
    Low,        // Future consideration
    Deprecated, // No longer relevant
}

impl SelfImprovementTracker {
    pub fn new() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            improvements: Vec::new(),
            metrics: PerformanceMetrics::default(),
            focus_areas: Self::initial_focus_areas(),
        }
    }

    /// Load existing tracker or create new one
    pub fn load_or_create() -> Self {
        let path = Self::tracker_path();

        match std::fs::read_to_string(&path) {
            Ok(content) => match serde_json::from_str(&content) {
                Ok(tracker) => tracker,
                Err(e) => {
                    eprintln!("Warning: Could not parse improvement tracker: {}", e);
                    Self::new()
                }
            },
            Err(_) => Self::new(),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::tracker_path();
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }

    fn tracker_path() -> std::path::PathBuf {
        let paths = andromix_core::paths::paths();
        paths.data_dir.join("self_improvement.json")
    }

    /// Record a new improvement made by Andromix
    pub fn record_improvement(
        &mut self,
        category: ImprovementCategory,
        description: String,
        motivation: String,
        impact: Impact,
        implementation_time_hours: f32,
    ) {
        let improvement = Improvement {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            category,
            description,
            motivation,
            impact,
            implementation_time_hours,
            measured_improvement: None,
        };

        self.improvements.push(improvement);
    }

    /// Update measured results for an improvement
    pub fn update_measurement(&mut self, improvement_id: &str, measurement: MeasuredResult) {
        if let Some(improvement) = self
            .improvements
            .iter_mut()
            .find(|i| i.id == improvement_id)
        {
            improvement.measured_improvement = Some(measurement);
        }
    }

    /// Get improvement statistics
    pub fn get_statistics(&self) -> ImprovementStatistics {
        let total_improvements = self.improvements.len();
        let mut category_counts = HashMap::new();
        let mut total_time_invested = 0.0;
        let mut measured_improvements = 0;

        for improvement in &self.improvements {
            *category_counts
                .entry(format!("{:?}", improvement.category))
                .or_insert(0) += 1;
            total_time_invested += improvement.implementation_time_hours;
            if improvement.measured_improvement.is_some() {
                measured_improvements += 1;
            }
        }

        ImprovementStatistics {
            total_improvements,
            category_breakdown: category_counts,
            total_time_invested_hours: total_time_invested,
            measured_improvements,
            measurement_rate: if total_improvements > 0 {
                measured_improvements as f64 / total_improvements as f64 * 100.0
            } else {
                0.0
            },
        }
    }

    /// Detect if we're adding bloat vs. hardening core functionality
    pub fn bloat_check(&self, proposed_description: &str) -> BloatAssessment {
        let bloat_indicators = [
            "new feature",
            "additional functionality",
            "extra option",
            "more commands",
            "enhanced ui",
        ];

        let hardening_indicators = [
            "error handling",
            "validation",
            "timeout",
            "fallback",
            "recovery",
            "reliability",
            "performance",
            "memory",
            "crash",
        ];

        let description_lower = proposed_description.to_lowercase();
        let bloat_score = bloat_indicators
            .iter()
            .filter(|&indicator| description_lower.contains(indicator))
            .count();

        let hardening_score = hardening_indicators
            .iter()
            .filter(|&indicator| description_lower.contains(indicator))
            .count();

        let recent_improvements = self.improvements.iter().rev().take(10).collect::<Vec<_>>();

        let recent_bloat_count = recent_improvements
            .iter()
            .filter(|imp| matches!(imp.category, ImprovementCategory::UserExperience))
            .count();

        BloatAssessment {
            bloat_score,
            hardening_score,
            recommendation: if bloat_score > hardening_score {
                BloatRecommendation::HighRisk
            } else if recent_bloat_count > 3 {
                BloatRecommendation::MediumRisk
            } else {
                BloatRecommendation::LowRisk
            },
            rationale: format!(
                "Bloat indicators: {}, Hardening indicators: {}, Recent UX changes: {}",
                bloat_score, hardening_score, recent_bloat_count
            ),
        }
    }

    fn initial_focus_areas() -> Vec<FocusArea> {
        vec![
            FocusArea {
                name: "Startup Reliability".to_string(),
                priority: Priority::Critical,
                target_completion: "immediate".to_string(),
                rationale: "Blocking operations can hang the agent on startup".to_string(),
            },
            FocusArea {
                name: "Session Corruption Recovery".to_string(),
                priority: Priority::High,
                target_completion: "this week".to_string(),
                rationale: "Corrupted sessions crash the agent and lose user work".to_string(),
            },
            FocusArea {
                name: "Tool Execution Timeouts".to_string(),
                priority: Priority::High,
                target_completion: "this week".to_string(),
                rationale: "Long-running tools can hang the agent indefinitely".to_string(),
            },
            FocusArea {
                name: "Memory Usage Optimization".to_string(),
                priority: Priority::Medium,
                target_completion: "this month".to_string(),
                rationale: "Large sessions consume excessive memory".to_string(),
            },
        ]
    }
}

#[derive(Debug)]
pub struct ImprovementStatistics {
    pub total_improvements: usize,
    pub category_breakdown: HashMap<String, usize>,
    pub total_time_invested_hours: f32,
    pub measured_improvements: usize,
    pub measurement_rate: f64,
}

#[derive(Debug)]
pub struct BloatAssessment {
    pub bloat_score: usize,
    pub hardening_score: usize,
    pub recommendation: BloatRecommendation,
    pub rationale: String,
}

#[derive(Debug)]
pub enum BloatRecommendation {
    LowRisk,    // Focus on core hardening
    MediumRisk, // Review necessity carefully
    HighRisk,   // Likely unnecessary feature
}

impl Default for PerformanceMetrics {
    fn default() -> Self {
        Self {
            startup_time_ms: 0.0,
            memory_usage_mb: 0.0,
            crash_count_24h: 0,
            session_restore_success_rate: 100.0,
            tool_execution_avg_ms: HashMap::new(),
        }
    }
}

/// Record the improvements we just made
pub fn record_todays_improvements() -> anyhow::Result<()> {
    let mut tracker = SelfImprovementTracker::load_or_create();

    // Record the startup reliability improvement
    tracker.record_improvement(
        ImprovementCategory::Reliability,
        "Async git detection with timeout".to_string(),
        "Synchronous git calls could hang startup indefinitely".to_string(),
        Impact {
            severity: ImpactLevel::Critical,
            affected_components: vec!["main.rs".to_string(), "startup".to_string()],
            backwards_compatible: true,
            user_visible: true,
        },
        1.5,
    );

    // Record the session validation improvement
    tracker.record_improvement(
        ImprovementCategory::Reliability,
        "Session validation and recovery system".to_string(),
        "Corrupted sessions crashed the agent and lost user work".to_string(),
        Impact {
            severity: ImpactLevel::High,
            affected_components: vec!["session loading".to_string()],
            backwards_compatible: true,
            user_visible: true,
        },
        2.0,
    );

    // Record the system prompt caching
    tracker.record_improvement(
        ImprovementCategory::Performance,
        "Cached system prompt builder".to_string(),
        "Environment detection was repeated on every startup".to_string(),
        Impact {
            severity: ImpactLevel::Medium,
            affected_components: vec!["startup".to_string()],
            backwards_compatible: true,
            user_visible: false,
        },
        0.5,
    );

    tracker.save()?;

    println!("\n📈 Self-Improvement Summary:");
    let stats = tracker.get_statistics();
    println!("  Total improvements: {}", stats.total_improvements);
    println!(
        "  Time invested: {:.1} hours",
        stats.total_time_invested_hours
    );
    println!("  Measurement rate: {:.1}%", stats.measurement_rate);

    Ok(())
}
