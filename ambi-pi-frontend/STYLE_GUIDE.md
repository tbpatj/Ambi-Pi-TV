# Ambi-Pi UI style guide

How screens and components should look. The reference screen is the TV
mapping menu (`src/routes/device/[id]/sync/[sourceId]/+page.svelte`); when in
doubt, copy what it does.

The app is a phone-first, dark-only UI. It is used one-handed, often in a dim
room next to a TV, so it favours big tap targets, quiet colours and few words.

## Principles

1. **Grouped lists over loose boxes.** Related settings sit in one rounded card,
   split into rows by hairlines, like iOS Settings. Avoid stacking many
   separately bordered boxes.
2. **One icon tile per row.** Every row leads with a small tinted square holding
   its icon. This is what makes a screen scannable.
3. **Quiet by default, colour for meaning.** Surfaces are slate. Blue means
   interactive or active, green means live/syncing, red means destructive,
   amber means a warning. Nothing is coloured just for decoration.
4. **Say less.** A label plus at most one short detail line. If a detail line
   truncates on a 375px-wide phone, shorten it rather than wrap it.
5. **Advanced controls are collapsed.** Show the common case; tuck precision
   controls behind a collapsible row (see the zone card's "Part of the edge").

## Tokens

Defined in `src/app.css` (Tailwind v4 `@theme`), plus Tailwind's slate scale.

| Role                    | Class                                                                  | Notes                                               |
| ----------------------- | ---------------------------------------------------------------------- | --------------------------------------------------- |
| Page background         | `bg-background-dark` (`#101622`)                                       | Set on the page shell.                              |
| Card / group surface    | `bg-slate-900/80`                                                      | Rounded `2xl`, no border.                           |
| Inset / control surface | `bg-slate-800`                                                         | Selects, steppers, secondary buttons inside a card. |
| Hairline divider        | `border-white/5`                                                       | Between rows in a group.                            |
| Primary (interactive)   | `bg-primary` / `text-primary` (`#135bec`)                              | Solid only for the one main action on a screen.     |
| Primary tint            | `bg-primary/15` + `text-blue-300`                                      | Icon tiles, selected chips, toggled buttons.        |
| Live / success          | `text-emerald-300`, `bg-emerald-500/10`, dot `bg-emerald-400`          | "Syncing", "Live".                                  |
| Danger                  | `text-red-400`, `bg-red-500/10`; confirm state `bg-red-600 text-white` | Deletes.                                            |
| Warning                 | `text-amber-300`, `bg-amber-500/10`                                    | Non-blocking problems.                              |
| Text: primary           | `text-white`                                                           | Titles and row labels.                              |
| Text: secondary         | `text-slate-400`                                                       | Detail lines, values.                               |
| Text: tertiary          | `text-slate-500`                                                       | Hints, ids, empty states.                           |

Do not use `gray-*`, `#92a4c9`, `#192233` or other one-off hex colours in new
code. Use the slate scale above.

### Type

Font is Space Grotesk (`font-display`), set globally.

| Use                           | Classes                                                                   |
| ----------------------------- | ------------------------------------------------------------------------- |
| Page title (in the top bar)   | `text-lg font-bold`                                                       |
| Screen heading                | `text-xl font-bold text-white` (wizard steps use `text-2xl`)              |
| Section label (above a group) | `px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase` |
| Row label                     | `text-sm font-semibold text-white`                                        |
| Row detail                    | `text-xs text-slate-400` (add `truncate`)                                 |
| Numbers / ids / LED indices   | `font-mono`                                                               |

### Radius and spacing

- Groups and cards: `rounded-2xl`. Controls inside them: `rounded-lg`. Pills: `rounded-full`.
- Page side padding `px-4`. Space between sections `mt-6`/`gap-6`.
- Rows: `px-4 py-3.5`, `gap-3` between icon tile, text and trailing element.
- Minimum tap target 36px (`size-9`); prefer 44px (`h-11`) for primary controls.

### Icons

Material Symbols Outlined, loaded from Google Fonts in `src/routes/+layout.svelte`.

- **Always size icons with an important modifier**, e.g. `text-[20px]!`. Google's
  stylesheet sets `font-size: 24px` outside Tailwind's layers, so plain
  `text-sm`/`text-xl` on an icon is silently ignored.
- Add `leading-none` when an icon sits inline with text so it centres vertically.
- Sizes: 20px in icon tiles and buttons, 14–16px inline with small text, 12px for
  tiny affordances (e.g. collapsible headers).
- Use an outline/off variant to show state where one exists (e.g. `lightbulb`
  vs `emoji_objects` for the strip light-up toggle).

## Components

Copy these class strings. If you need the same pattern in a third place,
extract a component into `src/lib/components/`.

### Page shell

```svelte
<div class="bg-background-dark relative mx-auto flex min-h-screen w-full max-w-md flex-col">
	<BreadCrumb onBack={...} title="Screen Title" />
	<main class="flex flex-1 flex-col gap-6 px-4 pb-8">…</main>
</div>
```

### Section with a grouped list

```svelte
<section>
	<h2 class="px-1 pb-2 text-xs font-semibold tracking-wider text-slate-500 uppercase">Sync</h2>
	<div class="overflow-hidden rounded-2xl bg-slate-900/80">
		<!-- rows; every row after the first gets border-t border-white/5 -->
	</div>
</section>
```

### Row

```svelte
<a href="…" class="flex items-center gap-3 px-4 py-3.5 transition-colors hover:bg-white/5">
	<span
		class="bg-primary/15 flex size-9 shrink-0 items-center justify-center rounded-lg text-blue-300"
	>
		<span class="material-symbols-outlined text-[20px]!">tune</span>
	</span>
	<span class="min-w-0 flex-1">
		<span class="block text-sm font-semibold text-white">Configure mapping</span>
		<span class="block truncate text-xs text-slate-400">Adjust the zones on each edge</span>
	</span>
	<span class="material-symbols-outlined text-[20px]! text-slate-500">chevron_right</span>
</a>
```

Use the `SettingRow` component (`src/lib/components/layout/SettingRow.svelte`)
rather than copying this markup: it takes `icon`, `label`, `detail`, `error`,
`divider`, `href` (link row with a chevron) and a trailing control as children.

Trailing element options: a chevron (navigates), a value (`text-sm text-slate-400`),
a switch, or a compact select/input (`h-10 rounded-lg bg-slate-800`, `w-32` for
selects). Compact selects need short option text ("GPIO 18", "WS2812B"); put
the longer explanation in the row's detail line. Settings rows save on change
(blur or Enter for text fields), and show failures in the row's `error`. A row that is only informational is a `div`
without the hover.

**Call-to-action row** (something the user must do, e.g. "Calibrate TV screen"):
same row, but the icon tile is solid, `bg-primary text-white`.

### Status pill

```svelte
<span
	class="flex items-center gap-1.5 rounded-full bg-emerald-500/10 px-2.5 py-1 text-xs font-medium text-emerald-300"
>
	<span class="size-1.5 rounded-full bg-emerald-400"></span>Syncing
</span>
```

Inactive: `bg-slate-800 text-slate-400`, dot `bg-slate-500`.

### Select

```svelte
<div class="relative">
	<select
		class="focus:ring-primary h-11 w-full cursor-pointer appearance-none truncate rounded-lg bg-slate-800 pr-10 pl-3 text-sm text-white outline-none focus:ring-2"
	>
		…
	</select>
	<span
		class="material-symbols-outlined pointer-events-none absolute top-1/2 right-3 -translate-y-1/2 text-[20px]! text-slate-400"
		>expand_more</span
	>
</div>
```

Always give a select an accessible name (`aria-label`, or a `<label for>`).

### Icon button

Square, same height as the control beside it:
`flex size-11 items-center justify-center rounded-lg bg-slate-800 text-slate-300 hover:text-white disabled:opacity-40`.
Toggled on: `bg-primary/20 text-blue-300`, with `aria-pressed`. Always set
`aria-label` and `title`.

### Form fields

Use the shared components instead of styling inputs by hand:
`Input`, `DropDown` and `InputWrapper` in `src/lib/components/input/`.

- Label above the control: `px-1 text-sm font-semibold text-white`, in sentence case ("Data pin", not "Data Pin"). Write "LED", never "Led".
- Control: `h-12 rounded-lg bg-slate-800 px-4 text-sm text-white`, focus `ring-2 ring-primary`, placeholder `text-slate-500`, trailing icon 20px `text-slate-400`.
- Hint below: `px-1 text-xs text-slate-500`. Error below: `px-1 text-xs font-medium text-red-400`, and the control gets `bg-red-500/10 ring-1 ring-red-500/60`.
- Stack fields with `space-y-6`.

### Buttons

- One main action per screen: `Button` (`src/lib/components/input/Button.svelte`), primary, full width, at the bottom. Don't add a leading arrow icon to "Next"; icons go on actions like Add or Save.
- `Button` variants: `primary` (solid blue), `secondary` (`bg-slate-800`), `outline` (`border-slate-700`, for a third, less likely answer), `ghost`, and `danger` (red tint, as in Destructive actions).
- Small inline actions inside a card: `h-7 rounded-lg px-2 text-[11px]` with a 14px icon (see the zone card's Reverse button).

### Destructive actions

A full-width red button at the bottom of the screen, never in the middle of a
list: `bg-red-500/10 text-red-400`. The first tap arms it ("Tap again to
delete", `bg-red-600 text-white`) and shows a Cancel link; the second tap acts.
No modal dialogs.

### Switch

Use for an on/off setting that applies immediately: 51×31 track,
`bg-primary` on, `bg-slate-700` off, white 27px knob, `role="switch"` and
`aria-checked`.
Use the `Switch` component (`src/lib/components/input/Switch.svelte`) as a
row's trailing control.

### Colour input

`ColorInput` (`src/lib/components/input/ColorInput.svelte`): a native colour
picker drawn as a 40px rounded swatch on `bg-slate-800`, used as a row's
trailing control. It reports changes while the picker is open, so debounce
saves (~250 ms).

### Sliders

- Single value: native `<input type="range" class="accent-primary h-2 w-full">`.
- Ranges: `RangeSlider` (`src/lib/components/input/RangeSlider.svelte`). Its
  filled part can be dragged to move both ends.
- Pair a slider with `Stepper` buttons when exact values matter.

### Empty, loading and error states

- Loading / not found: centred `px-6 py-12 text-center text-slate-500` text.
- Empty list: a dashed card, `rounded-2xl border border-dashed border-slate-700 p-5 text-center`, with an icon and one sentence of guidance.
- Errors: `text-sm text-red-400` near the action that failed.

## Checklist for a new screen or component

- [ ] Uses the page shell and `BreadCrumb`, or the device page's top bar.
- [ ] Settings are grouped into `rounded-2xl bg-slate-900/80` cards with section labels.
- [ ] Rows have an icon tile, a label and at most one detail line, with no truncation on a 375px screen.
- [ ] Only slate, primary, emerald, red and amber colours.
- [ ] Every icon is sized with `text-[Npx]!`.
- [ ] Tap targets are at least 36px; icon-only buttons have `aria-label`.
- [ ] Checked in the browser at the mobile viewport (375×812).
