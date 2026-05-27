export interface AskStreamState {
  status: string;
  sql: string | null;
  text: string;
  result: string | null;
  isDone: boolean;
  error: string | null;
}

export interface TemplateResult {
  sql: string;
  columns: string[];
  rows: string[][];
}
