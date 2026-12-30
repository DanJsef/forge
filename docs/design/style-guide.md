# Forge style guide

Forge is **Quiet**: flat surfaces, hairlines instead of boxes, one violet primary action, hierarchy carried by type and spacing. Data-heavy tool surfaces switch to **dense** mode, which tightens rows and adds pane headers but keeps every component identical. [ADR 0011](../adr/0011-quiet-design-system.md) records why.

- Values: [`src/design/tokens.css`](../../src/design/tokens.css), the only place raw colours and sizes live.
- Components: [`src/design/components.css`](../../src/design/components.css).
- Specimen: `npm run dev:preview`, then `http://127.0.0.1:1421/preview.html?scenario=style-guide`. It renders every component in every state from those two files.

This guide was chosen from three variants; V2, Quiet + ghost, won.

## Building UI

1. Choose the surface: Quiet, or dense if the screen is one of the dense surfaces below.
2. Compose it from the shared components. When a look is missing, add it to `components.css` and to the specimen (`src/preview/StyleGuide.tsx`) in the same change.
3. Write feature CSS for layout only (grid, flex, gaps, widths, overflow), with `var(--…)` values.
4. Apply the copy rules to every label.
5. Compare the screen with the specimen in the browser preview; capture evidence as the [verification policy](../testing/verification-policy.md) describes.

Done when every interactive element uses a shared component class, the feature CSS contains no colour, font-size, radius or shadow literal, and any new component state appears in the specimen.

## Surfaces

**Quiet** is the default: content sits on `--surface-base`, groups are separated by hairlines and spacing, and a `.card` appears only where a section needs its own boundary.

**Dense** applies to the Git module, the tool blocks of a work group's conversation, and diffs, and nowhere else. The conversation around those blocks is Quiet. Mark the container `.dense`. It allows 26px rows, 12px body text, monospace for machine data, `.pane` regions with header bars and `.pane-sidebar` columns. Panes alone do not make a surface dense: Quiet also uses them, without `.dense`, for a list beside the details of its selected item. Buttons, fields, tabs, selection and colours stay exactly as in Quiet.

**Shell.** Every project screen starts with the shared breadcrumb bar (`.workspace-topbar`, a `navigation` landmark named Breadcrumb, pinned at the top, full width). It is the one place that shows where the operator is and what they can do: project, section crumb (a button when the screen is below it, current-page text otherwise), the screen's trail, its status `.chip`s, its actions on the right as standard secondary and primary buttons, then the ⌘K hint. No screen repeats its location in a title, and no screen has a back button. At narrow widths the actions wrap to a second line inside the bar. A trail with more than three ancestors shows the first one, a "…" menu holding the middle ones, then the direct parent; ancestor crumbs and long titles end in an ellipsis. A screen's first content starts `--space-6` below the bar. The rail ends with `.rail-version`, one muted meta line naming the build: "Forge 1.0.0", or "Forge Dev 1.0.0" with its commit and "uncommitted changes".

## Tokens

### Colour

| Role | Meaning |
|---|---|
| `--surface-sunken` | Rail, code blocks, pane sidebars |
| `--surface-base` | Workspace background |
| `--surface-panel` | Panes, cards, dialogs; hovered or selected row on base |
| `--surface-raised` | Secondary buttons, menus, pane headers; hovered or selected row inside a pane or card |
| `--surface-hover` | Hover on raised surfaces, selected segment |
| `--surface-field` | Field backgrounds |
| `--border` | Hairlines and the one-pixel edges of floating surfaces |
| `--surface-document` | Behind embedded documents such as PDFs, which assume a white page |
| `--text`, `--text-muted` | Body text; secondary text and meta |
| `--accent`, `--accent-text` | Interactive, selected, focus and brand, nothing else; `--accent-text` for text-sized accent |
| `--success` | Pass, ready, integrated, saved |
| `--warning` | Needs attention, blocked, warning |
| `--danger` | Failure, destructive actions |
| `--tint-*` | Backgrounds of toned things: chips, callouts, attention rows |
| `--scrollbar-thumb`, `--scrollbar-thumb-active` | Scrollbar thumb; brighter while hovered or dragged |

Stage dots (`.stage-dot`) are an identity set told apart by shape, exempt from these meanings: Done stays violet and In-progress amber.

### Type

| Token | Size | Use |
|---|---|---|
| `--type-document` | 31 | Ticket title only, weight 400 |
| `--type-stat` | 24 | Progress numbers, weight 500 |
| `--type-page` | 18 | Page title, weight 600 |
| `--type-section` | 15 | Section heading, dialog title, weight 600 |
| `--type-body` | 13 | Body, buttons, fields |
| `--type-secondary` | 12 | Secondary text, dense body, tabs |
| `--type-meta` | 11 | Meta, counts, chips |

Weights are 400, 500 and 600. `--font-mono` at 12 or 11 is for machine identifiers: ticket references, hashes, branches, paths.

### Space, shape, motion

- Spacing follows the 4px grid: `--space-1` (4) through `--space-10` (40).
- Radius: 0 for rows, panes and callouts; `--radius-control` (4) for buttons, fields, chips and segmented controls; `--radius-surface` (8) for cards and floating surfaces.
- Controls are `--control-height` (32) everywhere, dense included. Rows are `--row-height` (40), dense rows `--row-height-dense` (26).
- `--shadow-overlay` belongs to floating surfaces only. Dialogs and menus enter with `--motion-enter`; motion is off under reduced-motion.

## Components

### Buttons

| Class | Use |
|---|---|
| `.primary-button` | The one main commit action of a surface (Create ticket, Save repository, Send) |
| `.secondary-button` | Every other action, toolbars included |
| `.secondary-button.danger-text` | Destructive actions; the final confirm sits in a `.callout.danger` |
| `.text-button` | An action that reads as a link inside text (Open Project settings) |
| `.quiet-action` | Small row- or heading-level actions (+ Add, Edit) |

A keyboard hint is a `kbd` inside the button. Disabled controls show at 45% opacity with the default cursor.

### Fields

Wrap each control in `.field` with its label first and optional help in `small`; a control with no visible label (a filter box) takes `.input` and an `aria-label`. Placeholders show an example, never the label; only the answer box, which has no visible label, says there what to type.

### Checkbox

Every checkbox is the `Checkbox` component (`src/Checkbox.tsx`), never a bare native input: a native checkbox for keyboard, form and indeterminate semantics over a drawn 16px box in a 28px hit area (32px with `gutter`, in the ticket-list gutter). Unchecked is the field fill with a hairline, stepping up one surface on hover; checked and indeterminate (`indeterminate` prop) fill with accent and draw the check or minus glyph in `--surface-sunken`. Disabled and focus follow the shared rules. Wrap it in a `label` with its text, or give it an `aria-label`.

### Stepper

`.stepper` changes a small whole number one at a time: a minus and a plus button around the value, in a `role="group"` named for what it sets. Use it where the value sits beside what it affects, such as the work group limit; use a field for anything typed. At the lowest value the minus button is `aria-disabled`, not `disabled`, so it keeps the focus.

### Tabs and segmented controls

`.tabs` (buttons with `role="tab"` and `aria-selected`) switches between content views. `.segmented` (buttons with `aria-pressed`) switches how the same content is shown: History or Local changes, Inline or Side by side.

### Rows

`.list-row` is the only selectable shape: square, borderless, full width.

- **Hover**: the background steps up one surface.
- **Selected** means the chosen items (`aria-selected`, `aria-pressed`, `aria-current`, or `data-checked` for checked ticket rows): the same step plus a 2px violet bar on the left. The current ticket row is not Selected; only its focus ring shows it.
- **Needs attention** (`data-attention="true"`, the glossary state): a 2px amber bar on the right and the amber tint; add an `.attention-label` reading "Needs attention" inside the row. Selected and needing attention shows both bars over the tint.
- A row's readiness (Ready, or Blocked · N) is a `.chip` with tone `.success` or `.warning`. A queued ticket has another before it, also in the breadcrumb bar of its page: neutral "Queued · 1st" with its place, or "Queued · Cannot start" in `.warning` with the reason as its `title`. Other warnings are coloured text inside the row, without bars or tint.
- The selected background comes from `--row-selected`, which `.pane` and `.card` already raise. A container on another surface sets it to the surface one step up.
- Focus draws inside the row so scroll areas never clip it.

### Open work group

An open work group (`src/Workbench.tsx`) fills the workspace below the breadcrumb bar as two regions divided by a hairline: the run list (272px) and the open run. Only the run list, the conversation and long blocks inside it scroll; the page never does. When the workspace is narrower than 760px, the run list stands above the run, at most 28% of the window height.

The run has a header, its conversation and the answer box, all as wide as the region. The header names the step and the ticket, which ends in an ellipsis when space runs out, and holds the `.tabs` that switch between Conversation and Changes, whose underline lies on the header's hairline. Nothing repeats the run's state in words: its mark in the run list, the end of its conversation and its answer box say it.

### Run list

The run list (`RunList` in `src/RunList.tsx`, classes `.run-list` and `.run-lane`) shows a whole work group in one column: "N of M integrated" over a `.progress-track`, then Preparation when the workflow has it, the included tickets in scope order, and Combined workflow.

- Each starts with a `StateMark` (`.state-mark`), told apart by shape as well as colour, with its state as its accessible name: a check (Done), a turning ring (Working), a filled amber diamond (Needs attention), a hollow dot (Waiting), two bars (Paused), a filled square (Stopped). The mark replaces the amber bar, tint and `.attention-label` of other rows.
- Under a ticket's title stands its reference, then the tickets it waits for ("after PV-15"), or in the warning tone why it could not start.
- One with runs is a `.list-row` button that opens its run needing attention, else its latest. One without runs is plain text, not a disabled button, so it stays readable.
- The one holding the open run lists its runs in `.run-lane-runs`; the open run is the Selected row. Repeated runs of a step are numbered ("Implement, run 2"), and only runs that work, need attention or were paused with their group carry a mark. A finished run whose session Forge keeps open but idle does not work.

### Answer box

The answer box (`AnswerBox` in `src/AnswerBox.tsx`, classes `.answer-box*`) stands below a run's conversation, as wide as it, and is the one place where the operator tells its agent anything. It holds only the actions that apply to the run.

- **Working**: "Message the agent", with Pause and Send. **Paused**: "Optional instruction", with Resume.
- **Needs attention**: an amber edge, and on top `.answer-box-request` reading "Needs your answer" over the agent's full question, or "Needs attention" over Forge's reason. Below the field, the step's outcomes follow the words "Or finish as", then Run again, then Answer while the session is open. A Merger has no outcomes.
- **Group paused**: no box, only the muted line `.answer-box-paused` saying to resume the group to reply. What the run asks stands in the "Needs attention" notice above its conversation instead, and typed text returns with the box.
- **Finished**: no box, only `.answer-box-command` with Copy command once Forge has released the session. Text that was never sent stays in the field until the operator clears it.
- Answer, Send or Resume is the one primary action, at the far end; the others are secondary. Enter sends and Shift+Enter breaks the line; where nothing can be sent, Enter breaks the line too.
- The field grows with its text up to 200px, then scrolls. It has no help text. Pausing, Resuming and a pause Forge cannot confirm are one short status among the actions.
- A failed or unconfirmed action is a `.callout.danger` right above the box, and the text stays.

### Conversation

A run's conversation reads as a chat. Its parts are in `src/ConversationMessage.tsx`; each is an `article` whose accessible name says who sent it.

- **Agent**: Markdown on the surface, with its sender named for screen readers only. A response that was cut off ends in a `.chat-note` ("Stopped · Incomplete response").
- **Thinking** (`.chat-thought`, `src/Thought.tsx`): muted Markdown at the secondary size, where the agent had it, named "Thought" for screen readers. It takes at most 6 lines as displayed, then "Show more", which turns into "Show less". The button shows only when text is hidden. Keyboard focus on a link in a cut off thought expands it. Code in it wraps.
- **Operator**: plain text in a `.chat-bubble` on the right. A message the agent never received has a `.chat-note` under it saying so.
- **Forge**: muted plain text (`.chat-text`) under the name Forge.
- **Show earlier messages** (`.quiet-action`) stands at the top while older messages are not loaded; scrolling up loads them too.
- **Instructions** (`.chat-instructions`): the message that started the run, as one folded line at the start.
- **Report** (`.chat-report`): the outcome as a `.chip` over its Markdown summary, where the agent made it. Only Needs attention has a tone, because the other outcomes are names the operator made up. One that no longer counts has `data-superseded`: muted, with "Superseded" beside the chip.
- An outcome the operator chose follows in a bubble, "You chose Approved", then the note. It stays where it was made when later work reaches the same session.
- A working run ends with a `.loading` line saying what it does now ("Running npm test").

### Tool blocks

What an agent did shows where it did it, in recorded order (`src/ToolBlock.tsx`, `src/ToolFold.tsx`).

- **Edit or new file** (`.tool-block`): the file, its `.tool-added` and `.tool-removed` counts, and a `.tool-diff`. A longer diff shows 14 lines from 2 above its first change, with "Show 36 more lines" below it. A run's Changes view shows each file this way.
- **Command** (`.tool-block`): the command line over the last 6 lines of its `.tool-output`, or 20 when it failed, with "Show 11 earlier lines" above them. A command step's run is one such block. Output is plain text. Lines over 300 characters and command lines of several lines are cut until the block is expanded.
- Only a call that runs, failed or was left behind by a run that ended says so, at the end of its title: a `.loading` "Running", a `.chip.danger` "Failed" or a `.chip` "Stopped".
- **Successful commands in a row** fold into one `.tool-fold` line ("Ran 12 commands") that opens to their blocks. A command alone, a failed one and a running one stay in sight. A command the operator expanded keeps its line open when others fold with it. A thought parts folded lines, as the agent's prose does.
- **Read, search, skill or unknown tool** (`.tool-fold`): one `.quiet-action` line for consecutive calls ("Read 2 files, loaded skill tdd · 1 failed"). It opens to its calls, and each call to its full output, with the arguments of a skill or an unknown tool. A line with one call opens straight to that call's details, under a `.tool-call` line with a read's full path and range or a search's pattern.
- Both buttons turn into "Show less". An expanded block is at most 60% of the window height and scrolls inside itself, sideways too. What the operator expanded stays expanded while the agent works.

### Scrollbars

Every scroll area gets the Quiet scrollbar from `scrollbars.css`, which the app and preview import and the landing page does not; feature CSS never restyles it. A `--scrollbar-size` (10px) gutter holds a transparent track and a 6px pill thumb in `--scrollbar-thumb`, which brightens to `--scrollbar-thumb-active` while hovered or dragged; that state keeps 3:1 against the sunken through raised surfaces. Add `scrollbar-gutter: stable` where content would shift when the scrollbar appears.

### Chips

`.chip` labels a status (tones `.success`, `.warning`, `.danger`; neutral by default) or a Git ref (`.chip.ref`, with `.remote` drawn dashed). Chips are 11px and sentence case.

A ref chip never grows past its container: a long ref ends in an ellipsis, so give it a `title` with the full ref (the native tooltip).

Text kept on one line (`white-space: nowrap`) must clip its overflow in the same rule (`text-overflow`, or `overflow`/`overflow-x` of `hidden`, `clip`, `auto` or `scroll`), or carry a `/* nowrap: <reason> */` comment directly before the rule saying why its text stays short. The design stylesheet test enforces this. Other text wraps.

`.count-badge` counts what waits for the operator on a navigation row or project: work groups needing attention, including paused ones whose Resume was refused and stopped ones that came back after a crash, saved groups Forge cannot open, and queued ones that cannot start. It is a bold amber pill, never shown at zero, with an accessible label naming what it counts. It stays distinct from the plain muted unfinished-ticket count.

### Callouts

`.callout` carries notices and in-place confirmations: neutral by default, or `.success`, `.warning`, `.danger`. A leading `strong` takes the tone colour as the title. A destructive confirmation is a `.callout.danger` placed where the action was, with its buttons in `.callout-actions`: the destructive `.secondary-button.danger-text` first, then Cancel.

Above an open work group's conversation stand only notices that concern the whole group and are true now: a problem that belongs to no run, an agent exit Forge cannot confirm, a command whose result is unknown, and lost live state with Try again.

### Headings and tables

`.section-title` heads a section inside a page (an `h3`), and `.item-title` heads one item in it, such as a fieldset's `legend`. `.list-heading` is a muted title over a list, with its `.list-heading-count` at the far end, such as a command palette section. `.data-table` is a captioned table of muted column heads and top-aligned cells.

`.bounded-item` is one of several like things inside a group, such as a parallel target or an outcome: a bordered well on the base surface. Its `.bounded-item-head` names the item (a `strong` or `code`, muted `span`s for context, a `span.danger-text` for a problem) and ends with a quiet Remove in the danger tone whose aria-label names the item. Use it only when a group repeats items; a single item stays plain fields.

### Surfaces and overlays

- `.card`: a Quiet section needing its own boundary; `.card.floating` when it is anchored over content, like a popover.
- `.card.group-card`: one work group on the Work groups overview: `.group-card-meta` (reference, time running, live agents) and the status chip, a `.group-card-title` button that opens the group, and the feature branch as a `.chip.ref`. Below them `.group-card-progress` holds a `.progress-track` (one segment per included ticket, marked by `data-state`) and "N of M integrated · phase"; `.group-card-lines` lists `.group-card-line` rows (reference, title with running activity, step, Integrated or Could not start), taken from the same lanes as the run list, with `.group-card-more` past four tickets and the Combined workflow line last. Needs attention: `data-attention` draws the warning edge and `.group-card-request` shows the operator request under an `.attention-label` naming its ticket and step. An idle group also shows its `.answer-window`. A paused group has the neutral Paused chip and no edge or request, since nothing in it waits for the operator until it is resumed. When Resume was refused it has the edge, and `.group-card-request` lists the reasons under "Could not resume"; the open group lists them in a "Could not resume" notice.
- `.card.group-card.group-card-ended`: a compact ended group: reference and time since it ended, the status chip (Completed, Stopped, Stopped · retained work, Start rejected), the title button, a full-width `.progress-track` of integrated tickets, the outcome line in `.group-card-meta`, for a stopped group that still counts a second one saying it still takes a place in the limit, and a `.quiet-action` Dismiss. One that came back stopped because Forge did not close normally needs attention: `data-attention` draws the edge and `.group-card-request` says so under "Forge did not close normally".
- An unreadable saved group is a `.card.group-card.group-card-ended` with `data-attention` in the Unreadable section above Ended: the reference, or "Unknown ticket" or "Unknown project", and the `.chip.danger` Unreadable; the title as plain text, since the group cannot be opened; the feature branch as a `.chip.ref` when known; the reason in `.group-card-request` under "Forge cannot open this group"; and Dismiss as its only action, after a `.group-card-meta` line saying that branches and worktrees stay.
- `.answer-window`: what an idle work group shows about its answer window. While it runs, an `.answer-window-bar` drains in the warning tone over the time "left to answer"; afterwards only the sentence "Not counted towards the limit. It resumes as soon as you answer."
- `.queue-panel`: a project's queue on the Work groups overview. Top to bottom: `.queue-heading` with the title and Hold queue or Resume queue, `.queue-meter` ("N of M working" in `.queue-meter-count`, or "working, paused, stopped or unreadable" with the states the counted groups are in, the limit `.stepper`, and a `.progress-track` with one pip per group), `.queue-next` with one sentence saying what starts next and when (naming an unanswered group and its time left when that makes room), then the paused, stopped and unreadable groups that still take a place when they keep it from starting, or that the queue is held and whether Forge held it on opening, the `.queue-list`, then Queue work group. The list scrolls inside the panel. `.docked` makes it a full-height sidebar flush with the window's right edge, `--queue-height` tall; below 1100px it is a bordered block between Running and Ended. An archived project shows it without the stepper and the buttons.
- `.queue-entry`: one queued work group: a `.queue-grip` button that drags it or moves it with Arrow up and down, a block with the place and reference (then Starting while it is checked) in `.group-card-meta`, the title and, when the project has several workflows, "Workflow: " with its name in a muted `small`, and a "…" button opening a `.menu` with Move to top, Edit and Remove from queue. Both buttons are disabled while it is Starting and absent in an archived project. While dragging, `data-dragging` fades the entry and `data-drop` (`before` or `after`) draws the violet line where it lands, beside the amber bar of an entry that cannot start. One that cannot start has `data-attention`, the attention row's tint and bar, and its reason after an `.attention-label` reading "Cannot start", then `.queue-entry-fixes` with Edit and Retry as `.quiet-action` buttons. Retry reads "Checking…" while its checks run again.
- `.progress-track`: one segment per item; a done segment (`data-done="true"` or `data-state="integrated"`) takes the success tone, `data-state="attention"` the warning tone, `data-state="working"` a neutral one. In the queue panel, groups past the limit take the warning tone.
- `.pane` with an optional `header` bar, and `.pane-sidebar`: dense regions, and in Quiet the list beside the details of the selected item, as in Project settings › Labels. There the list stands above the details when the section is narrow.
- `.dialog` in a `.dialog-backdrop`: every modal. Actions sit in `.dialog-actions`, primary last; one that only shows something has a Close button in its corner instead. One that asks before a group action, such as Continue work, lists what will happen to each ticket under `.item-title` headings; what prevents confirming stands above them in a `.callout.warning`.
- `.fact-list`: a `dl` of facts to look up, a muted term beside its value, with identifiers, paths and refs in `code`. An open work group keeps its machine facts, warnings and logs in the Details dialog (`src/WorkGroupDetails.tsx`), whose button counts the group's warnings ("Details · 2 warnings").
- `.menu`: context and overflow actions, anchored to their trigger; a destructive item takes `.danger-text`.
- `.toast`: a transient app-wide notice such as stale data or the place a queued work group took.
- The attachment viewer is the one full-screen exception.

### States and icons

- Empty: `.empty-state`, a plain muted sentence ("No subtickets yet").
- Loading: content loading into place shows skeleton shapes like that content; a running action shows the `.loading` spinner with text saying what it does.
- `Skeleton` (`src/Skeleton.tsx`): compose `SkeletonLine`, `SkeletonRow`, `SkeletonBlock` and `SkeletonMedia` (an image or PDF frame) into the shape of the content, with a `label` naming what is loading ("Loading comments") for its hidden status. Muted bars on the raised surface with one shimmer band sweeping all of them together every 1.6 s; it fades in after 200 ms in CSS, so fast loads never flash, and holds still under reduced motion (the 200 ms delay stays, as one step).
- Icons come from the `Icon` component at 16px, muted until hovered.

## Copy

- Sentence case for every label, heading, button and menu item: "Queue work group".
- Labels carry no ellipsis; a button that opens a dialog is named for its result: "Pull", "New ticket".
- Symbols are icons from `Icon`, never typed glyphs such as "+".
- Headings are never uppercase.
- UI text uses the terms in [GLOSSARY.md](../../GLOSSARY.md): Work group, Ticket, Needs attention.

## Landing surface

The teaser landing page (`src/landing/`, [ADR 0012](../adr/0012-landing-page-second-vite-entry.md)) extends Quiet; it does not replace it. Four exceptions are approved for the landing surface only. Their tokens live in `src/design/landing-tokens.css`, which only the landing page loads, and they never appear in the app:

1. Prototype A1's display and lede sizes, which the app's type scale lacks (`--display-*`): headings above the app's 31px maximum, the narrow-screen caption and statement sizes, and the 21px and 17px ledes. Other landing text uses the app's `--type-*` tokens.
2. The soft violet brand glow behind the hero and the call to action (`--brand-glow`).
3. 32px tile padding instead of the standard card's 16px (`--tile-padding`).
4. The product window: its traffic-light dots (`--window-dot`, `--window-dot-radius`), the overlay shadow that lifts it off the page, and a terminal box that has no app equivalent.

The same sheet names the page layout the app's `--space-*` scale does not reach (`--nav-height`, `--landing-space-*`); these are layout values, not visual exceptions.

Landing stylesheets take every value from tokens, like any feature sheet; `src/design/literals.test.ts` checks them and fails when an app sheet uses a landing token.

## Styling mechanics

Style with plain CSS: tokens in `tokens.css`, the reset, page base and shared classes in `components.css`, layout in the feature's own stylesheet. Forge does not use Tailwind. A component that needs a new state changes `components.css` and the specimen together, and `src/design/tokens.test.ts` keeps every token pair at WCAG AA. `src/design/literals.test.ts` fails when a feature stylesheet holds a colour literal, a non-token font size, radius or shadow, or restyles a shared class.
