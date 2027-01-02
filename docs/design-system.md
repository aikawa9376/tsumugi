# Tsumugi Design System

Visual principles, tokens, spacing rhythm, typography and component conventions shared across the PC desktop window (`crates/window-egui`) and the Android app (`android/`).

Every UI change follows this document. When a better pattern replaces a rule here, update this file in the same change.

---

## 1. Principles

1. **Quiet chrome, loud signals.** Strip decorative borders, beveled keycaps, nested card boxes and heavy filled pills so only state changes and actionable work draw the eye.
2. **Preserve meaningful visual anchors.** Never remove bot portraits, entity kind icons or icon-first Details tabs in the name of minimalism. A quiet shell makes those small anchors scan instantaneously.
3. **Never drop capabilities or Vim ergonomics.** Vim navigation, embedded Neovim, Project vs Repository boundaries and user custom keybindings are non-negotiable.
4. **One semantic role per color.** Surfaces and UI chrome stay neutral. Chromatic colors are reserved strictly for the **6 status tones** and **6 entity kinds**.
5. **Calm motion, zero idle cost.** Among status marks only `Working` animates (breathing dot or ripple). `Attention` never blinks.
   - On PC egui, only user cursor and selection moves may trigger brief spatial motion (console and Neovim cursor trails, cross-pane focus trails, selection highlights and tab underlines). Show input and text unobscured on frame zero.
   - Use exponential or critical damping. Snap exactly within 0.5pt or at 160ms, whichever comes first. Snap immediately on first paint, scroll, resize, tab switch, modal open/close, alternate screen change or IME composition (intra-pane trails also snap on pane switch).
   - Stop requesting repaints on the settling frame. Background, unfocused, off-screen, disabled (including `animation_time <= 0`) and resting motion costs **0 redraws and 0 polls**.
6. **No magic numbers.** Use named tokens (`crates/window-egui/src/tokens.rs` on PC; `Theme.kt` / `TsumugiSpacing` on Android) rather than scattering literal floats or `dp` values.

---

## 2. Color System

### 2.1 Semantic Roles (PC & Android)

- **6 Status Tones** (derived by `core`; clients only map tone to color):
  - `Working` — blue (animated breathing dot when active & visible)
  - `Attention` — amber (static, high contrast, never pulses)
  - `Done` — green
  - `Error` — red / rose
  - `Dropped` — muted rose / mauve (distinct from `Idle`)
  - `Idle` — muted neutral
- **6 Entity Kinds** (applied **only** to icons and small `0.14`-alpha icon tiles, never to body text or card surfaces):
  - `Project` (copper), `Repo` (green), `Session` (blue), `Bot` (violet), `Issue` (gold), `Port` (cyan).
- **Dense list rule:** In Overview/Catch Up summaries, show non-zero counts as colored status chips; in dense lists, use status dot + text color rather than filled pills.

### 2.2 PC Dynamic Palette (`crates/window-shared/src/themes.rs`)

- Every PC color derives automatically from the user's Ghostty terminal palette (Dark or Light).
- `crates/window-egui` must read colors exclusively via `theme.var("--...")` or `theme.tone(...)`. Hardcoded `Color32::from_rgb` / `from_black_alpha` literals are forbidden in UI code.
- Key structural tokens: `--panel`, `--side`, `--ground`, `--raised`, `--select`, `--track`, `--divider`, `--line`, `--line-strong`, `--shadow`, `--accent`, `--text` .. `--text-4`, `--run`, `--wait`, `--done`, `--fail`, `--dropped`, `--coord`.
- In a two-column diff `--done` is what was only added, `--fail` what was only removed and `--run` what took others' place, for the lines, the marked words and the band that joins them; a one-column diff keeps `--fail` and `--done`. An aligned diff draws each change's upper and lower edge as one line across both sides and the gutter (`ribbons::edge`: `1px` at `0.30`, light `0.34`; `1.5px` at `0.72`, light `0.76`, where the cursor or pointer is in it), over the grounds and over its neighbours' when stronger. The gutter is `--panel`, its `1px --divider` rails left out where a change passes.
- **Surface steps, the same way in Dark and Light:** `--ground` → `--panel` → `--side` → `--raised` → `--divider` → `--select` → `--line` → `--line-strong` → `--focus-line` → `--focus-border` → `--text-3`, each nearer the text than the one before. `--panel` is the theme's background unchanged and the ground of the whole window, side panels, header and status bar included, parted by `1px --divider`. The lighter steps are accents: they mark what is chosen, written in or lifted.
  - `--ground`: sunk in or behind a panel (code blocks, Settings and browser background, `--veil`).
  - `--side`: a part set off within a panel: Board lanes, Review's file list, a viewer's line numbers. Never a whole side panel.
  - `--raised`: what is selected without focus, inputs, cards, menus and dialogs. `--select`: what is selected with focus, hover.
  - Each step is a distance in OKLab lightness from `--panel`, found between the theme's background and foreground, so a theme of little contrast (Solarized) shows the same steps as one of much (Carbonfox): Dark / Light `--side` 2.6 / 1.8, `--raised` 5.4 / 4.0, `--divider` 7.5 / 5.2, `--select` 9.2 / 7.2, `--line` 10.5 / 7.4, `--line-strong` 14.5 / 10.5.
  - **Surfaces are still:** a pane's ground never changes with the focus; the `--accent` hairline alone shows it.

### 2.3 Android Neutral Monochrome Palette (`Theme.kt`)

Android uses an achromatic neutral theme so it harmonizes with any PC Ghostty theme and guarantees zero hue collision between UI chrome (`primary` / `primaryContainer`) and status tones (`Done` green / `Working` blue).

| Material 3 Role | Light | Dark | Purpose |
| --- | --- | --- | --- |
| `primary` | `#181A1F` | `#E4E7EC` | Primary CTA, active filter chip, active tab underline (soft off-white on OLED dark) |
| `onPrimary` | `#FFFFFF` | `#0E0F12` | Content on `primary` |
| `primaryContainer` | `#E4E6EB` | `#23262E` | User chat bubbles, selected containers (completely separate from `Done` green) |
| `onPrimaryContainer` | `#181A1F` | `#EAECEF` | Content on `primaryContainer` |
| `secondary` / `onSecondary` | `#4A4E57` / `#FFFFFF` | `#B2B7C2` / `#14161A` | Secondary controls |
| `secondaryContainer` / `onSecondaryContainer` | `#ECEEF2` / `#252830` | `#262932` / `#DCE0E8` | Auxiliary chips & hover/toggle fills |
| `background` | `#F6F7F8` | `#0E0F12` | App ground |
| `surface` | `#FFFFFF` | `#16171B` | Primary cards, panels and top/bottom bars |
| `surfaceVariant` | `#ECEDF0` | `#22242B` | Inputs & subtle surfaces |
| `surfaceContainerLowest` | `#FFFFFF` | `#0A0B0E` | Deep inset (code blocks, diff backgrounds) |
| `surfaceContainerLow` | `#F9FAFB` | `#121317` | Nested sections & secondary bands |
| `surfaceContainer` | `#F1F2F4` | `#191B20` | Standard sheets & containers |
| `surfaceContainerHigh` | `#E8EAEE` | `#1F2127` | Elevated inputs, chips, swipe action backgrounds |
| `surfaceContainerHighest` | `#DFE2E8` | `#282B33` | Pressed / highest elevation surfaces |
| `onSurface` / `onSurfaceVariant` | `#15171C` / `#555A65` | `#EAECEF` / `#9599A3` | Primary body (~APCA Lc 85) / muted metadata (~Lc 48) |
| `outline` / `outlineVariant` | `#7A808D` / `#D8DCE3` | `#6D727E` / `#2A2D35` | Focus rings / `1.dp` card borders & hairline dividers |
| `error` / `errorContainer` | `#9E1F2E` / `#FADCE0` | `#F28B9B` / `#3D1A22` | Unified with `StatusTone.Error` |

| Android `StatusColors` | Light Container / Content | Dark Container / Content |
| --- | --- | --- |
| `Working` | `#DCEAF8` / `#1B4F82` | `#1B2A3E` / `#719CD6` |
| `Attention` | `#FBEBC4` / `#6E4600` | `#382C14` / `#DBC074` |
| `Done` | `#D8EFE5` / `#14533C` | `#1C2F28` / `#81B29A` |
| `Idle` | `#ECEDF0` / `#555A65` | `#1F2127` / `#9599A3` |
| `Error` | `#FADCE0` / `#9E1F2E` | `#3D1A22` / `#F28B9B` |
| `Dropped` | `#F0E2E7` / `#754558` | `#2E2228` / `#C48A9B` |

Android home-screen widgets (`res/values/colors.xml`, `res/values-night/colors.xml`) mirror the same neutral surfaces (`#FFFFFF` / `#16171B`), buttons (`#E8EAEE` / `#23262E`) and status ink colors.

---

## 3. Typography & Numerals

### 3.1 PC (`crates/window-egui/src/theme.rs`)

- **Interface stack (strict fallback order):**
  1. Bundled static `Inter 4.1` (`Inter-Regular.ttf`, `Inter-Bold.ttf`) for Latin, digits and punctuation.
  2. System `Noto Sans CJK JP` (shared-file mmap via `fontdb`, prioritized before Korean; never bundle multi-megabyte CJK fonts into the binary).
  3. System `Noto Sans` / `DejaVu Sans` → `Noto Sans Symbols` / `Symbols 2` → **Color Emoji strictly last** (preserves emoji rendering and Japanese glyph priority).
- **Console / code fonts:** Keep existing monospace font discovery untouched.
- **Scale:** `10.5 / 11 / 12 / 13 (base) / 14 / 16 (conversation body, max width 960px) / 20 (headings)`.
- **Width measurement:** Always measure text/hints with actual egui `Galley` widths; never estimate with `chars().count() * N`.

### 3.2 Android (`Theme.kt`)

- System Roboto (Latin) + Noto Sans CJK JP (Japanese), SemiBold headings with negative letter spacing (`-0.9.sp` to `-0.25.sp`), `bodyMedium` line height `21.sp`.
- **Tabular numerals (`fontFeatureSettings = "tnum"`):** Enabled across `labelLarge`, `labelMedium`, `labelSmall`, `bodySmall`, `bodyMedium` and all monospace code/diff/counter styles so percentages, line numbers, issue tags and elapsed clocks align vertically without jitter.

---

## 4. Spatial Scale, Heights & Vertical Rhythm

Stacked elements must never collide (`0px` / `0dp` gaps between distinct rows, badges, headings or cards are bugs).

### 4.1 PC Scale (`px` — `crates/window-egui/src/tokens.rs`)

- **Spacing:** `XS=2`, `SM=4`, `MD=6`, `BASE=8`, `LG=12`, `XL=16`, `XXL=24`.
- **Corner radii:** `SM=4` (avatars, micro badges, diff frames), `MD=6` (selection fills, inline cards, inputs), `LG=10` (dialogs, settings groups, outer window). Never use `5`.
- **Chrome heights:** Header `34`, Tab strips (Sidebar / Center / Details) `34`, Status bar `26`, Split `.win-bar` `32`, Settings Linux title strip `30`.
- **List & row heights:**
  - Sidebar 1-line `LINE = 30` (inner fill `shrink2(0., 1.)` -> `2px` separation), 2-line `CARD = 58` (inner fill `52` -> `6px` gap, CJK-safe line pitch), `ENV_HEADING = 28` (+`8px` top gap).
  - Details `ScrollArea` default `item_spacing.y = 4`, `fact = 24`, `state_badge = 22`, `section` top `12` / bottom `6`, `head = 28` + bottom `6`, `gauge = 48` (label-to-bar `5`, note bottom `5`), `readiness = 26`, `host_processes = 22/24`, `log = 52`.
  - Conversation `RunHeader` / `ItemHeader = 30` (gap `6`), `Queued = 24` (gap `4`), Question option label-to-about `4` / padding `10`, Markdown heading `+14` top / code block `10` inner padding & `12` bottom gap / list item `6`.
  - Review `guide_list = 48` (CJK-safe 2 lines), `file_list = 28` (gap `2`), `plain_line` / `LINE_H = 22`, `FOLD_H = 26` (count in `12px` `--text-3`, then `8px` `·` `8px` and the scope in `12px` monospace `--text-2`, cut to the room and left out under `48px`), `FILE_H = 32` (+`8` top between files), comment card outer `8` / header-to-body `6`, `diff_gutter = 28` (aligned two-column diff).

### 4.2 Android Scale (`dp` — `TsumugiSpacing`)

- **Spacing:** `xs = 4.dp`, `sm = 6.dp`, `md = 8.dp`, `lg = 12.dp`, `xl = 16.dp`, `xxl = 20.dp`.
- **Touch targets vs visual density:**
  - Standalone controls (drawer, details, `+`, `✕`, `Ports`, send/pause) must provide **≥ `48.dp`** hit targets (via `minimumInteractiveComponentSize` or transparent padding when the visual glyph is `32–40.dp`).
  - Compact toolbars with `42–48.dp` tall tap boxes omit outer vertical padding. Each `PageToggle` tab is `48.dp` wide by `42.dp` high, with only a `2.dp` gap below the bar.
  - Dense scannable rows (such as `ReviewDiff` code lines) keep compact visual height (`25–26.dp` via `vertical = 4.dp`) to preserve screen density while keeping taps accurate.
- **Vertical rhythm baselines:**
  - `SessionCard`: `padding(14.dp)`, title column `spacedBy(6.dp)`, list `spacedBy(10.dp)`.
  - `Conversation`: turn boundary `16.dp`, intra-turn `10.dp`, `WorkRun` `spacedBy(6.dp)` with `min = 44.dp` rows + `6.dp` expanded body top padding, `TurnErrorCard` `spacedBy(8.dp)`, `QueuedMessages` `spacedBy(6.dp)`, `Markdown` heading `16.dp` top / paragraph `10.dp` / list `6.dp` / code `12.dp`.
  - `Review`: `ReviewDiff` comment container `padding(vertical = 6.dp)` + `spacedBy(6.dp)`, `HunkBlock` `8.dp`, mode tabs `vertical = 6.dp`, file list `spacedBy(6.dp)`.
  - `Overview` / `CatchUp` / `Questions` / `Issues`: inner multi-line rows `spacedBy(4.dp)` (never `0.dp`), `LimitBar` groups `10.dp`, project dividers `14.dp` top.
  - `HeldStartCard`: outer `horizontal = 16.dp, vertical = 8.dp` in `SessionDetail`, header `start = 16.dp, end = 8.dp, vertical = 12.dp`, meta column `spacedBy(4.dp)`, questions of the docked card at most `260.dp` or 38% of the screen.
  - Home widget: title-to-project `2dp`, header bottom `6dp`, reply list `marginVertical 8dp`, reply blocks `paddingVertical 4dp`, buttons `44dp`.

---

## 5. Component & Layout Conventions

### 5.1 Bot Portrait Sizes (Immutable)

Bot portraits never alter surrounding row height. Fix layout overlaps by adjusting layout spacing/columns, never by shrinking the portrait.

| Slot | PC (`bot_picture.rs`) | Android (`BotPictureIcon.kt`) |
| --- | --- | --- |
| Tab / Inline | `18 px` | `24 dp` |
| Sidebar Row / Title | `20 px` | `28 dp` |
| Details / List Card | `28 px` | `36 dp` |
| Hero / Preview | `48 px` | `44 dp` |

### 5.2 PC Frameless Chrome (`crates/window-egui`)

- **Panes & focus (`shell.rs`):** 3-pane edge-to-edge frameless layout separated solely by `1px --divider`. Do **not** draw a full-perimeter focus rectangle; indicate focus solely with a **`1.5px` `--accent` (alpha `0.7`) top hairline** on the focused pane.
- **Underline tabs everywhere:** `Tree | Agents`, Center tabs and Details tabs all use `34px` flat underline switches (`1.5px` active underline, `1px --divider` bottom edge) — no boxed segmented controls or heavy tab pills. Separate conversation tabs and tool tabs by `18px`. Keep Details tabs icon-only when inactive and icon + label when active.
- **Sidebar rows:** No box borders around rows; selected row uses flat `--select` (or `--raised` when unfocused) starting to the right of the vertical depth guide, with **no left blue bar**. Tree counts have transparent backgrounds. Separate `"Waiting on you"` with `1px --divider`.
- **Conversation & prompt:** User turns use a **`2.5px --line-strong` left vertical bar** + `16px` indent (no bubble box). The prompt dock sits **flush at the bottom** under `1px --divider` with an inline footer.
- **Header & status bar:** Top header `34px` with quiet waiting indicator (`bell` + `--wait` text, no filled pill). Bottom status bar `26px` with bold colored monospace mode text (no pill) and flat monospace key hints (no beveled keycap boxes). A screen capture's countdown stands in the header bar, where it covers nothing and takes no focus: a `--wait` pill ticking at `1 Hz` with an inline `Cancel`. A screen recording stands there too: a `--fail` pill with a still `--fail` dot, a `1 Hz` timer and inline `Stop` and `Cancel`, then a `--raised` pill with the working mark while its sheet is built; neither takes a key.
- **Unfocused consoles (`terminal/dim.rs`):** The terminal's own background at `opacity::UNFOCUSED` (`0.25`) over the console and its padding, never black or white, so the ground keeps its colour and only the text steps back.
- **Scrollbars (`theme.rs`, `terminal/scrollbar.rs`, `conversation/view.rs`)** use a trackless thumb at least `24px` long, `4px` wide at rest and `6px` on hover or drag. Inset it `3px` from the edge to clear a centred `6px` splitter, or `4px` at a frameless resize edge. Use `--text-2` at `0.22` outside the pane and `0.42` inside, then `--text` at `0.72` during interaction. Terminal and conversation use `--line-strong` and `--text-3` with a `4px` radius. The terminal shows its thumb while hovered or scrolled back. Put side padding inside the `ScrollArea`, keeping content at least `12px` and right-aligned controls at least `14px` from the edge. Keep `floating_allocated_width = 0` so the content width stays fixed.
- **Settings:** Group related settings rows inside `--panel` cards (`1px --line`, `10px` radius) divided internally by `1px --divider`.
  - Place page toolbars, introductions, heroes, footers and category headings directly on `--ground`. Start a separate card below each category.
  - Every card block has 16px horizontal and 8–12px vertical padding. Use `parts::row` or `parts::card_item` (12px), `parts::card_item_compact` for lists (8px), and `parts::card_note` for wrapping notes (8px, no divider). Inset dividers by 16px. Keep bare headings and unpadded widgets out of cards.
- **Dialogs (`forms/parts.rs: modal`, `modal_frame`):** `--raised`, `1px --line-strong`, `10px` radius and the `--shadow` drop over a `--scrim` backdrop. A confirmation leads with a `28px` tile (`6px` radius) holding a `15px` icon: `--fail` on `--fail-tint` where it destroys something, else `--text-2` on `--select`.
- Fixed-height action bars stay on one line. Shorten labels first, pin status and primary actions, then scroll the rest sideways. Give every action that can scroll out of sight a key or menu entry. Fade only overflowing edges over `16px`, without animation, scroll bars or drag scrolling. Inside scrolling content, wrap prose, items, links, chips, form choices and card footer buttons instead of scrolling sideways.
- Issue selection bars are `30px` high including the bottom `1px` divider. Buttons fill the hit area with a `22px` face, `6px` horizontal padding, `11px` text and `4px` corners. Local Issues uses a `28px` filter row and `52px` two-line rows with `6px` gaps.
- Issue actions open without dimming, right-aligned below the button. Use the context menu shadow, `--raised`, a `1px` `--line-strong` border and `10px` corners. Allow `220px` across including `4px` padding, `28px` rows with `13px` text and `6px` corners, `--select` on hover or cursor, and `8px` between groups. Only multiple connected machines need a `24px` heading in `11px` `--text-3`. Confirmation and results use `4px` between issues, `12px` between groups and fixed `32px` footer buttons.
- Use `32px` buttons in dialog footers and for form submission, `28px` buttons inside cards and lists, and `22px` buttons inside `30px` action bars. Weight and confirmation depend on the action at every size.
- **Buttons (`forms/parts.rs: button`):** `Danger` and `Primary` write in their own color, bold, on its tint under a `1px` edge of the same color, never on a solid fill. The key that presses one follows its words in a flat `18px` chip of the button's own ink (`button_with_key`).

### 5.3 Android Surfaces & Navigation (`android/`)

- **Terminals:** Use the Port hue and a still Working dot for Running. The trailing Hide typing switch shows an eye when off and a crossed eye on a secondaryContainer circle when on.
- **Card surfaces:** Primary cards (`SessionCard`, `Overview Panel`, `IssueRow`, `TimelineCard`, Guided Review chapters) use `surface` + `1.dp outlineVariant`. Reserve `surfaceContainerLow` for nested insets and secondary bands.
- **Hierarchy without indentation collapse:** Expand child workers at full card width with a left gutter rail (max 2 levels, never a nested tree).
- **Navigation icons:** Left top bar (`TsumugiBar`) shows `ic_menu_2` to open the drawer; session detail top-right shows `ic_info_circle` (never `ic_menu_2`).
- **Overlays & icons:** Use `ModalBottomSheet` (`skipPartiallyExpanded = true`) for multi-item pickers (including `BotChooser`), `TopAppBar` + left back arrow for fullscreen overlays, and `WorkspaceIcon(R.drawable.ic_chevron_down)` for all expand/collapse indicators (never raw Unicode `"▾"`/`"▸"`).
- **Swipe actions:** Render a `MaterialTheme.shapes.medium` container in `surfaceContainerHigh` + icon + `HapticFeedbackType.LongPress` on threshold cross, animated only during active drag.
- **Language consistency:** Keep all UI chrome strings in English across all screens (never mix hardcoded Japanese into isolated screens).

---

### 5.4 Timeline & Progress Hierarchy (PC & Android)

Lead with unfinished trees without a heading. Keep the headings for Below this
session and Subagents (Android) even when first. Fold Completed (N) last.
Divide adjacent sections only.

Emphasize the session’s own work with bold desktop titles and status borders
on Android. Use quieter surfaces for descendants and history. Reserve strong
descendant accents for blocked work and requests for input. Use flat rounded
status bars on the track color without gaps or end dots, with a neutral
summary above the counts. Android uses 4 dp for active trees and 3 dp
elsewhere.

Use static circular step marks (14 px desktop, 16 dp Android). Pending has
eight dashes, working starts with a fixed arc and dot and gains a clockwise
pie from noon as progress arrives, completed has a reversed check and blocked
has an exclamation ring.

## 6. Anti-Patterns (Reject in Review)

- `0px` / `0dp` gaps where badges, headings, comments or stacked rows visually touch.
- Hardcoded RGB/alpha colors in `crates/window-egui` instead of `theme.var` / `theme.tone`.
- Assigning `primary` / `primaryContainer` to green or blue on Android where it collides with `Done` or `Working`.
- Beveled 3D keycap boxes in the persistent PC status bar or full-pane purple focus rectangles.
- Box-in-box borders around sidebar rows, underline tabs or flat filter bars.
- Shrinking bot portraits to work around text overlap.
- Standalone Android controls smaller than `48.dp` touch target.
- Raw Unicode triangles (`▾`/`▸`) instead of vector chevrons, or `chars().count() * N` text width guesses.
- Numeric counters, percentages, line numbers or clocks without `tnum`.
- Destructive buttons filled with solid `--fail`, or dark keycap boxes inside a button.
- `Icon::PlayerStop` alone in a confirmation: its outline reads as a missing glyph (`□`).
- `egui::Frame::popup` for a modal.
- Continuous repaints or polling when unfocused, off-screen or at rest.
- Delayed pointer hover, bounce or overshoot.

---

## 7. Minimal Code Token Modules

### PC (`crates/window-egui/src/tokens.rs`)

```rust
pub mod space {
    pub const XS: f32 = 2.;
    pub const SM: f32 = 4.;
    pub const MD: f32 = 6.;
    pub const BASE: f32 = 8.;
    pub const LG: f32 = 12.;
    pub const XL: f32 = 16.;
    pub const XXL: f32 = 24.;
}
pub mod radius {
    pub const SM: f32 = 4.;
    pub const MD: f32 = 6.;
    pub const LG: f32 = 10.;
}
pub mod opacity {
    pub const UNFOCUSED: f32 = 0.25;
}
pub mod height {
    pub const HEADER: f32 = 34.;
    pub const TAB_BAR: f32 = 34.;
    pub const STATUS_BAR: f32 = 26.;
    pub const WIN_BAR: f32 = 32.;
    pub const LINE: f32 = 30.;
    pub const CARD: f32 = 58.;
    pub const ENV_HEADING: f32 = 28.;
    pub const FACT: f32 = 24.;
    pub const GAUGE: f32 = 48.;
    pub const GUIDE_ROW: f32 = 48.;
    pub const FILE_ROW: f32 = 28.;
    pub const DIFF_LINE: f32 = 22.;
}
```

### Android (`TsumugiSpacing` in `Theme.kt`)

```kotlin
internal object TsumugiSpacing {
    val xs = 4.dp
    val sm = 6.dp
    val md = 8.dp
    val lg = 12.dp
    val xl = 16.dp
    val xxl = 20.dp
    val touchTarget = 48.dp
}
```

---

## 8. Markdown Rendering (PC & Android)

Every full Markdown surface on **both** PC (`crates/window-egui`: `.md` files, Notebook, Details, Issues, GitHub threads and Conversations) and Android (`MarkdownText`: Conversations, Issues, Reports, Ended and Catch Up) uses the same tiered palette and component styling. Short plain preview snippets in Android `Sessions` list cards are excluded. All PC colors derive exclusively from existing `window-shared/src/themes.rs` tokens; Android maps the same semantic roles via `KindColors`, `StatusColors` and `ConversationColors` on its neutral monochrome surfaces.

- **Headings (H1–H4) & Inline Emphasis (Full Tiered Hues Everywhere):**
  - **H1** `--accent` / Android blue working ink + `1px` bottom divider (`size * 1.50` Bold, top `size * 1.4`), **H2** `--hue-port` / `Kind.Port` + `1px` bottom divider (`size * 1.28` Bold, top `size * 1.25`), **H3** `--hue-repo` / `Kind.Repo` (`size * 1.12` Bold, top `size * 1.0`), **H4** `--hue-project` / `Kind.Project` (`size * 1.00` Bold, top `size * 1.0`), H5/H6 `--text-2` / `onSurfaceVariant`.
  - **Links:** `--accent` on PC; blue link ink (`StatusColors.working.content`) on Android neutral surfaces so links stand out clearly against monochrome chrome.
  - **Bold** stays `--text` / `onSurface` (uncolored); **Italic** uses italic rendering (`TextFormat::italics = true` / `FontStyle.Italic`); **Strikethrough** uses `--text-3` / `onSurfaceVariant` with a `1px` strike line.
- **Inline Code:** `--hue-project` / `Kind.Project` text (links keep link blue) on `--raised` / `surfaceContainerHigh` fill with `1px` subtle hairline (`--line` alpha `0.65` / `outlineVariant`), `4px`/`4.dp` radius and `4px`/`4.dp` horizontal padding.
- **Code Blocks & Syntax Highlighting:** One palette of roles colours code everywhere on PC (`syntax::palette`: diffs, file viewers, Markdown and conversations): `Plain` → `--text`, `Comment` → `--text-3` italic, `Keyword` → `--coord`, `Function` and `Heading` → `--run`, `Type` → `--hue-issue`, `String` → `--done`, `Number` (constants and escapes too) → `--usage-cpu`, `Attribute` (built-ins, properties and macros too) → `--hue-project`, `Punctuation` (operators and modules too) → `--text-2`, `Added`/`Removed` → `--done`/`--fail` with `--done-tint`/`--fail-tint` line fill. A colour under 3:1 on `--side` is drawn toward `--text` until it reaches it; never write an RGB literal. Every role is set in the regular weight: `Bold Code` is kept for search matches and the words changed in a diff. In a diff the change shows by the ground, code or not and the same on its lines and the band between them (`ribbons::fill`: added `--done` `0.12`, removed `--fail` and replaced `--run` `0.13`, all `0.11` in light themes; where the cursor or pointer is in the change `0.22`/`0.23`, light `0.20`), and the sign in the same hue; cursor and hover lay `--text` at `0.06` (light `0.05`) over it instead of `--select`; a changed word is `Bold Code` in `--text` on its hue at `0.34` (light `0.28`), without underline, slanted too in a comment. Android colours the tokens of the zero-dependency lexer (`TokenKind`) with matching `ConversationColors`. Frame uses `--ground` / `surfaceContainerLowest` body + `1px` divider border + `6px`/`8.dp` radius, topped by a `26px` (`32.dp` on Android) `--raised` / `surfaceContainerHigh` header strip (language label left; persistent `Copy` button right that shows `--done` `Copied` for `1.5s`).
- **GitHub Alerts & Blockquotes:** Map `NOTE` (`--run` / `--run-tint-soft` / `InfoCircle`), `TIP` (`--done` / `0.08` tint / `Check`), `IMPORTANT` (`--coord` / `0.08` tint / `MessageQuestion`), `WARNING` (`--wait` / `--wait-tint-soft` / `AlertTriangle`), `CAUTION` (`--fail` / `0.08` tint / `AlertTriangle`) to borderless tinted cards with a `3px`/`3.dp` left accent bar and header icon. Plain `>` quotes stay unfilled with a `3px`/`3.dp` neutral bar and muted text.
- **Tables, Rules, Tasks & Frontmatter:** Tables use `1px` outer border, horizontal `1px` row dividers, `--raised` / `surfaceContainerHigh` bold header with stronger bottom rule, subtle even-row striping (`--surface-faint` / `surfaceContainerLow`), generous cell padding (`12×7px` PC) and `28px` min row height. Horizontal rules use `1px` hairline with `12px`/`12.dp` vertical margins. Completed task checkboxes fill with `--done` and strike through muted text. Leading YAML frontmatter renders as a compact key-value properties card with tag chips **only in `.md` files** (never applied to Issue/Conversation bodies).

