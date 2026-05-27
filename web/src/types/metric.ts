export interface MetricItem {
  id: string;
  key: string;
  display_name: string;
  expression: string | null;
  filters: string | null;
  description: string | null;
}

export interface DimensionItem {
  id: string;
  key: string;
  display_name: string;
  source_table: string;
  source_column: string;
  description: string | null;
}
