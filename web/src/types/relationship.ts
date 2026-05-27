export interface RelationshipItem {
  id: string;
  name: string;
  left_table: string;
  left_column: string;
  right_table: string;
  right_column: string;
  join_type: string;
  cardinality: string;
  confirmed: boolean;
}

export interface CreateRelationshipRequest {
  name?: string;
  left_table: string;
  left_column: string;
  right_table: string;
  right_column: string;
  join_type?: string;
  cardinality?: string;
}

export interface RelationshipSuggestion {
  relationship: RelationshipItem;
  reason: string;
}
