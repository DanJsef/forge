import { type KeyboardEvent, type ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import type { Project } from './generated/contracts';

export type CommandPaletteItem = {
  id: string;
  label: string;
  detail?: string;
  keywords?: string;
  /** Shows the shared needs-attention row look. */
  attention?: boolean;
  action(): void;
};

/** Sections arrive in reading order (Projects, Modules, Tickets, Actions, Work groups); Tab follows it. */
export type CommandPaletteSection = {
  id: 'projects' | 'modules' | 'tickets' | 'actions' | 'work-groups';
  title: string;
  items: CommandPaletteItem[];
};

const optionId = (id: string) => `palette-option-${id}`;
/** Breaks equal-strength ties for the highlight across sections. */
const tiePriority: CommandPaletteSection['id'][] = ['projects', 'modules', 'actions', 'tickets', 'work-groups'];

/** 0 exact, 1 starts with, 2 a word starts with (title or detail), 3 contains (title, detail or keywords). */
function matchStrength(item: CommandPaletteItem, needle: string) {
  const fields = [item.label, item.detail ?? ''].map((field) => field.toLocaleLowerCase());
  if (fields.includes(needle)) return 0;
  if (fields.some((field) => field.startsWith(needle))) return 1;
  if (fields.some((field) => ` ${field}`.includes(` ${needle}`))) return 2;
  return `${fields.join(' ')} ${item.keywords ?? ''}`.toLocaleLowerCase().includes(needle) ? 3 : undefined;
}

/** The Projects section, shared so every palette shows projects alike. */
export function projectsSection(
  projects: Project[],
  onSelect: (project: Project) => void,
  onCreate: () => void,
): CommandPaletteSection {
  return {
    id: 'projects',
    title: 'Projects',
    items: [
      ...projects.map((project) => ({
        id: `project-${project.id}`,
        label: project.name,
        detail: project.archived ? `${project.prefix} · Archived` : project.prefix,
        keywords: 'project switch',
        action: () => onSelect(project),
      })),
      { id: 'create-project', label: 'Create project', keywords: 'new manage', action: onCreate },
    ],
  };
}

export function CommandPalette({
  sections,
  initialId,
  onClose,
  returnFocus,
  children,
}: {
  sections: CommandPaletteSection[];
  /** Highlighted on an empty search when present; otherwise the first ticket. */
  initialId?: string;
  children?: ReactNode;
  onClose(): void;
  returnFocus?: HTMLElement;
}) {
  const [query, setQuery] = useState('');
  const [anchor, setAnchor] = useState<string>();
  const restoreFocus = useRef(true);
  const needle = query.trim().toLocaleLowerCase();
  const shown = useMemo(
    () =>
      sections.map((section) => ({
        ...section,
        matches: needle
          ? section.items
              .map((item) => ({ item, strength: matchStrength(item, needle) }))
              .filter((match): match is { item: CommandPaletteItem; strength: number } => match.strength !== undefined)
              .sort((a, b) => a.strength - b.strength)
              .map(({ item }) => item)
          : section.items,
      })),
    [sections, needle],
  );
  const has = (id: string | undefined) => shown.some((section) => section.matches.some((item) => item.id === id));
  const filled = shown.filter((section) => section.matches.length);
  const strongest = (a: (typeof filled)[number], b: (typeof filled)[number]) =>
    matchStrength(a.matches[0], needle)! - matchStrength(b.matches[0], needle)! ||
    tiePriority.indexOf(a.id) - tiePriority.indexOf(b.id);
  const defaultId = needle
    ? [...filled].sort(strongest)[0]?.matches[0].id
    : has(initialId)
      ? initialId
      : (filled.find((section) => section.id === 'tickets') ?? filled[0])?.matches[0].id;
  const activeId = has(anchor) ? anchor : defaultId;
  const sectionIndex = shown.findIndex((section) => section.matches.some((item) => item.id === activeId));
  const matches = sectionIndex < 0 ? [] : shown[sectionIndex].matches;
  const itemIndex = matches.findIndex((item) => item.id === activeId);

  useEffect(
    () => () => {
      if (restoreFocus.current) queueMicrotask(() => returnFocus?.focus());
    },
    [returnFocus],
  );
  useEffect(() => {
    if (activeId) document.getElementById(optionId(activeId))?.scrollIntoView?.({ block: 'nearest' });
  }, [activeId]);

  function run(item: CommandPaletteItem | undefined) {
    if (!item) return;
    restoreFocus.current = false;
    onClose();
    item.action();
  }

  function handleKeyDown(event: KeyboardEvent<HTMLElement>) {
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      onClose();
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const next = itemIndex + (event.key === 'ArrowDown' ? 1 : -1);
      if (matches[next]) setAnchor(matches[next].id);
    } else if (event.key === 'Tab') {
      event.preventDefault();
      const step = event.shiftKey ? -1 : 1;
      const from = sectionIndex < 0 ? (step > 0 ? -1 : 0) : sectionIndex;
      for (let offset = 1; offset <= shown.length; offset++) {
        const section = shown[(((from + step * offset) % shown.length) + shown.length) % shown.length];
        if (section.matches.length) return setAnchor(section.matches[0].id);
      }
    } else if (event.key === 'Enter' && event.target instanceof HTMLInputElement) {
      event.preventDefault();
      run(matches[itemIndex]);
    }
  }

  return createPortal(
    <div className="dialog-backdrop command-backdrop">
      <section
        className="dialog command-palette"
        role="dialog"
        aria-modal="true"
        aria-labelledby="command-palette-title"
        onKeyDown={handleKeyDown}
      >
        <h2 id="command-palette-title">Command palette</h2>
        <input
          className="input"
          autoFocus
          aria-label="Search tickets, projects, work groups, modules and actions"
          aria-activedescendant={activeId ? optionId(activeId) : undefined}
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setAnchor(undefined);
          }}
        />
        {children}
        <div className="command-grid">
          {shown.map((section) => (
            <section key={section.id} className={`command-section command-${section.id}`}>
              <h3 className="list-heading">
                {section.title} <span className="list-heading-count">{section.matches.length}</span>
              </h3>
              <div
                className="command-results"
                role="listbox"
                aria-label={`${section.title}, ${section.matches.length}`}
              >
                {section.matches.map((item) => (
                  <button
                    key={item.id}
                    id={optionId(item.id)}
                    className="list-row"
                    role="option"
                    tabIndex={-1}
                    aria-selected={item.id === activeId}
                    data-attention={item.attention || undefined}
                    onMouseMove={() => setAnchor(item.id)}
                    onClick={() => run(item)}
                  >
                    <span>{item.label}</span>
                    {item.detail && (
                      <small className={item.attention ? 'attention-label' : undefined}>{item.detail}</small>
                    )}
                  </button>
                ))}
                {!section.matches.length && needle && <p className="empty-state command-empty">No matches</p>}
              </div>
            </section>
          ))}
        </div>
        <p className="command-hint">
          <kbd>↑↓</kbd> Move <kbd>Tab</kbd> Next section <kbd>Enter</kbd> Open <kbd>Esc</kbd> Close
        </p>
      </section>
    </div>,
    document.body,
  );
}
