export interface AnalysisRunSummary {
  id: string;
  analysis_type: string;
  question: string | null;
  status: string;
  created_at: string | null;
  result_summary: string | null;
}

export interface AnalysisDetail {
  id: string;
  analysis_type: string;
  question: string | null;
  status: string;
  plan_json: string | null;
  sql: string | null;
  results: string[];
  warnings: string[];
  created_at: string | null;
}
