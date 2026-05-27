export interface ProjectSummary {
  id: string;
  key: string;
  name: string;
  root: string;
}

export interface CreateProjectRequest {
  name: string;
  root?: string;
}
