export interface TableInfo {
  table_name: string;
  estimated_rows: number | null;
  field_count: number;
}

export interface FieldProfile {
  name: string;
  data_type: string;
  null_ratio: number | null;
  estimated_distinct_count: number | null;
  top_values: string[];
  semantic_role: string | null;
}

export interface TableProfile {
  table_name: string;
  estimated_rows: number | null;
  fields: FieldProfile[];
}
