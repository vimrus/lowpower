export interface SemanticRoleItem {
  table_name: string;
  column_name: string;
  data_type: string;
  suggested_role: string;
  confirmed_role: string | null;
  confirmed_by_user: boolean;
  reason: string;
}

export interface ConfirmSemanticRoleRequest {
  column_name: string;
  role: string;
}

export const SEMANTIC_ROLES = [
  { value: 'time', label: '时间' },
  { value: 'subject_id', label: '主体 ID' },
  { value: 'behavior_condition_source', label: '行为/事件' },
  { value: 'numeric_measure', label: '数值指标' },
  { value: 'categorical_dimension', label: '分类维度' },
] as const;
