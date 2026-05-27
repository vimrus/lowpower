import { create } from 'zustand';

export type ContextPanelType = 'dataExplorer' | 'charts' | 'aiAnalyst' | 'schema' | null;

interface SidebarState {
  collapsed: boolean;
  contextPanel: ContextPanelType;
  toggleCollapsed: () => void;
  openContextPanel: (type: ContextPanelType) => void;
  closeContextPanel: () => void;
}

export const useSidebarStore = create<SidebarState>((set) => ({
  collapsed: false,
  contextPanel: null,
  toggleCollapsed: () => set((s) => ({ collapsed: !s.collapsed })),
  openContextPanel: (type) =>
    set((s) => ({
      contextPanel: s.contextPanel === type ? null : type,
    })),
  closeContextPanel: () => set({ contextPanel: null }),
}));
