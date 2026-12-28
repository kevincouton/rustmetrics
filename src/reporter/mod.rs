pub mod agent;
pub mod html;
pub mod human;
pub mod json;
pub mod markdown;
pub mod sarif;

use crate::model::Report;

pub trait Reporter {
    fn render(&self, report: &Report) -> String;
}

pub fn is_supported_format(format: &str) -> bool {
    matches!(
        format.trim().to_ascii_lowercase().as_str(),
        "human" | "json" | "markdown" | "md" | "html" | "sarif" | "agent" | "llm"
    )
}

pub fn reporter_for(format: &str) -> Box<dyn Reporter> {
    match format.trim().to_ascii_lowercase().as_str() {
        "json" => Box::new(json::JsonReporter),
        "markdown" | "md" => Box::new(markdown::MarkdownReporter),
        "html" => Box::new(html::HtmlReporter),
        "sarif" => Box::new(sarif::SarifReporter),
        "agent" | "llm" => Box::new(agent::AgentReporter::default()),
        _ => Box::new(human::HumanReporter),
    }
}
