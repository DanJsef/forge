import { useEffect } from 'react';
import type { Stage } from './generated/contracts';
import type { ProjectPreferences } from './preferences';

export function useProjectPreferences({
  view,
  search,
  labelId,
  ticketFilter,
  sort,
  direction,
  collapsed,
  selectedTicketRef,
  ticketOpen,
  onChange,
}: Omit<ProjectPreferences, 'collapsed'> & {
  collapsed: ReadonlySet<Stage>;
  onChange(preferences: ProjectPreferences): void;
}) {
  useEffect(() => {
    onChange({
      view,
      search,
      labelId,
      ticketFilter,
      sort,
      direction,
      collapsed: [...collapsed],
      selectedTicketRef,
      ticketOpen,
    });
  }, [collapsed, direction, labelId, onChange, search, selectedTicketRef, sort, ticketFilter, ticketOpen, view]);
}
