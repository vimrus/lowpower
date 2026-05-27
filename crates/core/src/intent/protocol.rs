use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntentAnalysisRequest {
    pub question: String,
    pub context: String,
    pub format_round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntentAnalysisResponse {
    pub raw_output: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntentRepairRequest {
    pub question: String,
    pub context: String,
    pub previous_output: String,
    pub feedback: String,
    pub format_round: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntentRepairResponse {
    pub repaired: bool,
    pub payload: String,
}

pub type IntentCandidateRequest = IntentAnalysisRequest;
pub type IntentCandidateResponse = IntentAnalysisResponse;
