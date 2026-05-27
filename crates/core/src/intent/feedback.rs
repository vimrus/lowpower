use super::validator::IntentValidationResult;

pub struct IntentFeedback;

impl IntentFeedback {
    pub fn build(validation: &IntentValidationResult) -> String {
        let mut output = String::from("ERRORS:\n");
        if validation.issues.is_empty() {
            output.push_str("- none\n");
        } else {
            for issue in &validation.issues {
                output.push_str("- ");
                output.push_str(&issue.message);
                output.push('\n');
            }
        }
        output.push_str("\nTASK:\nReturn corrected intent object only.");
        output
    }
}
