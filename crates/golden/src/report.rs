//! Structured JSON and Markdown reporting for Golden KOTOR Scenario runs.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Outcome {
    pub name: String,
    pub game: String,
    pub tier: String,
    pub passed: bool,
    pub skipped: Option<String>,
    pub failures: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SuiteReport {
    pub outcomes: Vec<Outcome>,
}

impl SuiteReport {
    pub fn any_failed(&self) -> bool {
        self.outcomes
            .iter()
            .any(|o| !o.passed && o.skipped.is_none())
    }

    pub fn summary_md(&self) -> String {
        let mut out = String::from("# Golden KOTOR Scenarios Report\n\n");
        out.push_str("| Scenario | Game | Tier | Result |\n");
        out.push_str("|---|---|---|---|\n");
        for o in &self.outcomes {
            let status = if let Some(reason) = &o.skipped {
                format!("SKIPPED ({reason})")
            } else if o.passed {
                "PASS".to_string()
            } else {
                format!("FAIL ({} errors)", o.failures.len())
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} |\n",
                o.name, o.game, o.tier, status
            ));
        }
        for o in self.outcomes.iter().filter(|o| !o.failures.is_empty()) {
            out.push_str(&format!("\n## {} ({}, {})\n", o.name, o.game, o.tier));
            for f in &o.failures {
                out.push_str(&format!("- {f}\n"));
            }
        }
        out
    }
}
