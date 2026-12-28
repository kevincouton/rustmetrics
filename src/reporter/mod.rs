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
        format,
        "human" | "json" | "markdown" | "md" | "html" | "sarif"
    )
}

pub fn reporter_for(format: &str) -> Box<dyn Reporter> {
    match format {
        "json" => Box::new(json::JsonReporter),
        "markdown" | "md" => Box::new(markdown::MarkdownReporter),
        "html" => Box::new(html::HtmlReporter),
        "sarif" => Box::new(sarif::SarifReporter),
        _ => Box::new(human::HumanReporter),
    }
}
