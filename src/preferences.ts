import type { SortDirection, Stage, TicketSort } from './generated/contracts';
import { stageOptions } from './ticketStages';

export const preferencesStorageKey = 'forge.navigation.v1';

export type ProjectPreferences = {
  view: 'active' | 'trash';
  search: string;
  labelId: string;
  ticketFilter: 'all' | 'ready' | 'blocked';
  sort: TicketSort;
  direction: SortDirection;
  collapsed: Stage[];
  selectedTicketRef?: string;
  ticketOpen: boolean;
};

export type NavigationPreferences = {
  version: 1;
  selectedProjectId?: string;
  showArchived: boolean;
  projects: Record<string, ProjectPreferences>;
};

export const defaultNavigationPreferences: NavigationPreferences = {
  version: 1,
  showArchived: false,
  projects: {},
};

const stages = stageOptions.map(({ value }) => value);
const sorts: TicketSort[] = ['created_at', 'updated_at', 'title', 'stage'];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function projectPreferences(stored: unknown): ProjectPreferences | undefined {
  if (!isRecord(stored)) return undefined;
  // v1 persisted names are a compatibility boundary, not a second domain model.
  const value: Record<string, unknown> = {
    ...stored,
    ticketFilter: stored.ticketFilter ?? stored.taskFilter,
    selectedTicketRef: stored.selectedTicketRef ?? stored.selectedTaskRef,
    ticketOpen: stored.ticketOpen ?? stored.taskOpen,
  };
  if (
    !['active', 'trash'].includes(String(value.view)) ||
    typeof value.search !== 'string' ||
    typeof value.labelId !== 'string' ||
    !['all', 'ready', 'blocked'].includes(String(value.ticketFilter)) ||
    !sorts.includes(value.sort as TicketSort) ||
    !['asc', 'desc'].includes(String(value.direction)) ||
    !Array.isArray(value.collapsed) ||
    !value.collapsed.every((stage) => stages.includes(stage as Stage)) ||
    (value.selectedTicketRef !== undefined && typeof value.selectedTicketRef !== 'string') ||
    typeof value.ticketOpen !== 'boolean'
  )
    return undefined;
  return value as ProjectPreferences;
}

export function loadNavigationPreferences(): NavigationPreferences {
  try {
    const raw = localStorage.getItem(preferencesStorageKey);
    if (!raw) return defaultNavigationPreferences;
    const value: unknown = JSON.parse(raw);
    if (
      !isRecord(value) ||
      value.version !== 1 ||
      typeof value.showArchived !== 'boolean' ||
      !isRecord(value.projects) ||
      (value.selectedProjectId !== undefined && typeof value.selectedProjectId !== 'string')
    )
      throw new Error('Invalid preferences');
    const projects: Record<string, ProjectPreferences> = {};
    for (const [id, preference] of Object.entries(value.projects)) {
      const parsed = projectPreferences(preference);
      if (!parsed) throw new Error('Invalid project preferences');
      projects[id] = parsed;
    }
    return { version: 1, selectedProjectId: value.selectedProjectId, showArchived: value.showArchived, projects };
  } catch {
    localStorage.removeItem(preferencesStorageKey);
    return defaultNavigationPreferences;
  }
}

export function saveNavigationPreferences(preferences: NavigationPreferences): void {
  try {
    localStorage.setItem(preferencesStorageKey, JSON.stringify(preferences));
  } catch {
    // Preferences are disposable. Domain operations must not depend on this write.
  }
}

const gitSectionsKey = 'forge.gitSections.v1';

function storedGitSections(): Record<string, string[]> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(gitSectionsKey) ?? '{}');
    return isRecord(value) ? (value as Record<string, string[]>) : {};
  } catch {
    return {};
  }
}

/** Git sidebar sections the operator expanded in a project; none by default. */
export function loadGitSections(project: string): string[] {
  const sections = storedGitSections()[project];
  return Array.isArray(sections) ? sections.filter((name) => typeof name === 'string') : [];
}

export function saveGitSections(project: string, sections: string[]): void {
  try {
    localStorage.setItem(gitSectionsKey, JSON.stringify({ ...storedGitSections(), [project]: sections }));
  } catch {
    // Preferences are disposable.
  }
}
