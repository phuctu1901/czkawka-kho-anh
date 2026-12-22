---
name: Kho Ảnh
description: Offline photo library for one family, in the visual language of Immich.
colors:
  indigo: "#4250af"
  indigo-on: "#ffffff"
  indigo-soft: "rgba(66, 80, 175, 0.12)"
  paper: "#ffffff"
  paper-muted: "#f1f1f4"
  paper-hover: "#eceef6"
  ink: "#1b1b1f"
  ink-muted: "#5f6270"
  ink-subtle: "#8a8d99"
  hairline: "#e2e3ea"
  tile-ground: "#e7e8ee"
  brick: "#c62828"
  brick-soft: "rgba(198, 40, 40, 0.1)"
  amber-ink: "#8a5300"
  amber-soft: "rgba(230, 150, 0, 0.16)"
  leaf: "#2e7d32"
  leaf-soft: "rgba(46, 125, 50, 0.12)"
  night: "#0a0a0a"
  night-elevated: "#1c1c1e"
  night-muted: "#212121"
  night-ink: "#e8e8ec"
  night-ink-muted: "#a6a8b3"
  night-ink-subtle: "#7c7e88"
  sky: "#accbfa"
  sky-on: "#0a1a3a"
typography:
  page-title:
    fontFamily: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif"
    fontSize: "18px"
    fontWeight: 600
    lineHeight: 1.45
  month:
    fontFamily: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif"
    fontSize: "22px"
    fontWeight: 500
    letterSpacing: "-0.01em"
  section:
    fontFamily: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif"
    fontSize: "16px"
    fontWeight: 600
  body:
    fontFamily: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.45
  small:
    fontFamily: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif"
    fontSize: "13px"
    fontWeight: 400
  label:
    fontFamily: "-apple-system, BlinkMacSystemFont, 'SF Pro Text', 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif"
    fontSize: "12px"
    fontWeight: 600
  path:
    fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "13px"
    fontWeight: 400
rounded:
  tile: "0px"
  field: "10px"
  card: "12px"
  dialog: "20px"
  pill: "999px"
spacing:
  grid-gap: "4px"
  xs: "8px"
  sm: "12px"
  md: "16px"
  lg: "24px"
  xl: "32px"
components:
  button:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.pill}"
    height: "38px"
    padding: "0 18px"
  button-primary:
    backgroundColor: "{colors.indigo}"
    textColor: "{colors.indigo-on}"
    rounded: "{rounded.pill}"
    height: "38px"
    padding: "0 18px"
  button-danger:
    backgroundColor: "{colors.brick}"
    textColor: "{colors.paper}"
    rounded: "{rounded.pill}"
    height: "38px"
    padding: "0 18px"
  icon-button:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    rounded: "{rounded.pill}"
    size: "40px"
  input:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.field}"
    height: "40px"
    padding: "0 14px"
  nav-item:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    rounded: "{rounded.pill}"
    height: "48px"
  nav-item-active:
    backgroundColor: "{colors.indigo-soft}"
    textColor: "{colors.indigo}"
  card:
    backgroundColor: "{colors.paper}"
    textColor: "{colors.ink}"
    rounded: "{rounded.card}"
    padding: "20px 24px"
  pill:
    backgroundColor: "{colors.paper-muted}"
    textColor: "{colors.ink-muted}"
    rounded: "{rounded.pill}"
    height: "22px"
    padding: "0 8px"
---

# Design System: Kho Ảnh

## Overview

**Creative North Star: "The family album on a quiet desk"**

Kho Ảnh borrows the visual language of Immich on purpose: an indigo accent, pill-shaped navigation
that bleeds off the left edge, a justified wall of photos with almost no gap, and a year scrubber on
the right. The owner knows this language from the server it replaces, and the interface is meant to
be recognised, not discovered. What Kho Ảnh adds is a second register for the maintenance pages
(iPhone, backup, cleanup, settings): narrow columns of bordered cards that read like a careful form,
because that is where files get moved and trust is earned.

Two registers, one system. On the timeline and in the viewer the photos are the only colour on the
page; chrome is white (or near-black), flat, and thin. On the maintenance pages the page is still
flat and white, colour appears only as state (indigo for the one primary action, brick for anything
that removes, amber for "be careful", leaf for "safe/done"), and every destructive control is spelled
out in words. Nothing is decorated: no gradients on surfaces, no glass, no display type.

**Key Characteristics:**

- System font everywhere, one family, a tight scale from 12 to 22 px.
- Flat surfaces separated by hairlines; shadow is reserved for things that float (dialogs, toasts,
  the search field while focused, scrubber labels).
- Pills for actions and navigation, soft rectangles (10 to 12 px) for fields and cards, square
  corners for photos in the grid.
- Indigo means "this is where you are" or "this is the main thing to do". Red always means files
  leave a place.
- Light and dark are both first-class; the viewer stage is always black.

## Colors

A restrained palette: one accent, four state hues, cool neutrals. Hex values are the canonical
source and live as CSS custom properties in `src/app.css` (`:root` and `:root.dark`).

### Primary

- **Indigo** (`--primary`, #4250af; in dark: **Sky**, #accbfa): the active navigation pill (as the
  12 % soft tint with indigo text), the one primary button of a page, selection checks, the progress
  fill, focus rings, links inside prose.

### Neutral

- **Paper** (`--bg`, #ffffff; dark **Night**, #0a0a0a): page and sidebar ground.
- **Paper Muted** (`--bg-muted`, #f1f1f4): the resting search field, pills, progress tracks, notice
  ground.
- **Paper Hover** (`--bg-hover`, #eceef6): hover ground of any clickable row or button.
- **Ink** (`--fg`, #1b1b1f), **Ink Muted** (`--fg-muted`, #5f6270), **Ink Subtle** (`--fg-subtle`,
  #8a8d99): text in three steps.
- **Hairline** (`--border`, #e2e3ea): dividers, card and field outlines.
- **Tile Ground** (`--tile-bg`, #e7e8ee): what a photo sits on before it loads.

### State

- **Brick** (`--danger`, #c62828 / dark #ff8a80) with **Brick Soft**: removing, errors.
- **Amber Ink** (`--warn`, #8a5300 / dark #ffcc80) with **Amber Soft**: caution, offline, skipped.
- **Leaf** (`--ok`, #2e7d32 / dark #a5d6a7) with **Leaf Soft**: done, safe, backed up.

### Named Rules

**The Red Means Leaving Rule.** Brick is used only where files leave a place (app trash, macOS
Trash) or something failed. A red filled button exists at most once per screen and its label says
where the files go.

**The One Indigo Button Rule.** A page has one filled indigo button: the next step. Everything else
is an outlined or ghost pill.

**The Tinted Text Rule.** Text on a soft state ground uses that state's ink (amber on amber-soft),
never grey.

## Typography

**Body and UI font:** the system UI font (`-apple-system`, SF Pro Text on macOS). It renders
Vietnamese diacritics cleanly at small sizes, which matters more here than character.
**Path font:** `ui-monospace` (SF Mono), used only for file paths, file names in lists, and the
recovery code, where character-level reading matters.

### Hierarchy

- **Month** (500, 22 px, -0.01em): the month heading in a timeline. The largest type in the app.
- **Page title** (600, 18 px): one per page, the `h1`.
- **Section** (600, 16 px): card titles, section heads.
- **Body** (400, 14 px, line-height 1.45): everything else. Prose is capped near 70 characters.
- **Small** (400, 13 px): secondary lines, hints, notices.
- **Label** (600, 12 px): pills, badges, counts. Section dividers in the sidebar and info panel are
  the same size, uppercase, tracked +0.04em, in Ink Subtle.
- Numbers that change (progress counts, sizes, badge counts) use tabular figures.

### Named Rules

**The No Display Rule.** There is no display face and no size above 28 px (the welcome title).
Hierarchy comes from weight and from space.

## Layout

- Shell: a 64 px top bar (brand, search, theme, settings) over a 256 px sidebar and the page.
  Sidebar items are 48 px pills flush to the left edge and rounded on the right.
- Timeline pages fill the page area edge to edge: 24 px left padding, 72 px on the right reserved
  for the scrubber. The grid is a justified-row layout with a 4 px gap and a target row height of
  235 px (170 px under 900 px of width, 110 px under 500 px).
- Other pages scroll inside `.page` (24 px top, 32 px sides, 48 px bottom) and open with a 56 px
  `.page-header`. Form-like pages keep their content in a single column capped at 760 px; grids of
  people and albums use `auto-fill` columns (140 px and 200 px minimum).
- Spacing steps are 4, 8, 12, 16, 24, 32. Inside a card: 20 px by 24 px padding, 16 px between
  cards, 8 to 12 px inside a group.
- The app is a desktop window; there are no phone breakpoints. It must hold together from 1100×700
  upward and degrade sensibly to about 900 px wide.

## Elevation & Depth

Flat by default. Depth is tonal (Paper against Paper Muted, hairlines) and a shadow appears only on
things that float above the page.

### Shadow Vocabulary

- **Float** (`--shadow`: `0 8px 28px rgba(0,0,0,0.18)`, dark `rgba(0,0,0,0.6)`): dialogs, toasts,
  the focused search field, scrubber labels.
- Overlays on photos (tile badges, viewer bar) use a short dark gradient or a 1 to 2 px drop shadow
  so white icons stay legible on any photo. These are legibility devices, not elevation.

### Named Rules

**The Floating Only Rule.** If it does not overlap other content, it has no shadow.

## Shapes

- **Pill (999 px):** buttons, icon buttons, navigation items, badges, segmented controls, the search
  field, progress bars.
- **Field (10 px):** inputs, notices, small covers.
- **Card (12 px):** cards and bordered lists; memory cards and album covers go up to 14 to 16 px.
- **Dialog (20 px):** modal panels.
- **Square:** photos in the timeline grid. A selected photo shrinks to 86 % and gains a 12 px
  radius, as in Immich.
- Faces are circles on the people page and in the info panel.
- Borders are always a full 1 px outline. No one-sided accent bars.

## Components

### Buttons (`.btn`)

Pills, 38 px high, 600 weight, 18 px side padding, optional 20 px leading icon with an 8 px gap.

- **Default:** Paper ground, hairline outline. Hover: Paper Hover.
- **Primary (`.primary`):** Indigo ground, white text. Hover: 8 % brighter.
- **Danger (`.danger`):** Brick ground, white text (dark theme: light brick with near-black text).
- **Ghost (`.ghost`):** no outline, transparent until hovered. Used for cancel and for toolbar
  actions; `.danger-text` colours a ghost button's label Brick.
- **Disabled:** 50 % opacity, default cursor. A busy button keeps its width and shows its
  in-progress label.
- **Focus:** 2 px Indigo ring, 2 px offset, on keyboard focus only.

### Icon buttons (`.icon-btn`)

40 px circles (32 to 34 px in dense rows), transparent, Paper Hover on hover. Icons are Material
Design Icons paths (`@mdi/js`) at 24 px, outline variants at rest and filled when active. Every icon
button carries an `aria-label` and a `title`.

### Inputs (`.input`)

40 px high, 10 px radius, hairline outline, Indigo outline on focus. Labels sit above the field in
13 px 600.

### Navigation (sidebar)

Pill rows with a 24 px icon, 16 px gap and a 500-weight label. Active: Indigo Soft ground, Indigo
text, filled icon, `aria-current="page"`. Cleanup tools show a count badge (22 px pill) that turns
Indigo when its row is active. Groups are separated by uppercase 12 px dividers.

### Cards (`.card`) and card stacks

Paper ground, hairline outline, 12 px radius, 20×24 px padding, stacked with 16 px gaps in a 760 px
column. A card title is a 16 px heading with an optional 20 px icon. Cards are never nested; a list
inside a card is a bordered list with hairline row dividers.

### Notices (`.notice`) and pills (`.pill`)

A notice is a 10 px-radius block with a leading 20 px icon and 13 px text on a soft state ground
(neutral, `.warn`, `.danger`, `.ok`). A pill is a 22 px 600-weight label in the same tones. Both
always pair colour with an icon or a word.

### Progress (`.progress`)

A 6 px pill track in Paper Muted with an Indigo fill. Always accompanied by a text line that names
the stage and a count ("14.169 / 24.120 tệp").

### Dialogs (`Modal`)

Centered panel, 20 px radius, 24 px padding, 440 px wide by default, Float shadow over a 45 % black
scrim. Title is an 18 px heading; actions are right-aligned with cancel (ghost) first and the
confirming action last. Esc and a click on the scrim cancel.

### Toasts

Bottom-centre, dark pill-ish block (14 px radius) with a close button; errors use Brick ground and
stay longer.

### Photo tile (signature)

A square-cornered photo filling its box. On hover a short top gradient and a selection circle
appear; badges sit in the corners (top right: video duration or Live Photo; bottom left: favourite,
offline, broken) in white with a drop shadow. Selected: the photo shrinks to 86 % with a 12 px
radius on a tile-ground field and the check turns Indigo on white.

### Date scrubber (signature)

A 64 px rail on the right edge of every timeline with year labels, month dots, an Indigo line for
the current position and a floating month label while scrolling or hovering.

## Do's and Don'ts

### Do:

- **Do** keep photos as the only saturated colour on timeline and viewer screens.
- **Do** say where files go on every destructive control ("Chuyển vào Thùng rác", "Chuyển vào Thùng
  rác macOS") and confirm with a dialog whose confirming button repeats that phrase.
- **Do** pair every progress bar with a stage name and a count, and every state colour with an icon
  or a word.
- **Do** use `var(--…)` tokens for every surface, text and state colour; literal colours are allowed
  only for overlays drawn on top of photos (white on black gradients).
- **Do** keep form pages in one 760 px column of cards with one Indigo button per page.
- **Do** give every icon-only control an `aria-label` and a `title`, and keep the 2 px Indigo focus
  ring visible on keyboard focus.

### Don't:

- **Don't** add gradients, glass or blur to surfaces, nest cards, or mark a box with a one-sided
  coloured bar.
- **Don't** introduce a second accent colour or a display typeface.
- **Don't** use Brick for anything that is not removal or failure, and don't put two filled red
  buttons on one screen.
- **Don't** show a spinner alone for work that takes longer than a few seconds; name the stage.
- **Don't** animate layout properties in the timeline, or add entrance animations to pages.
- **Don't** rely on hover to reveal the only way to do something.
