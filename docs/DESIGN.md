# Design

How Hush looks and why. Hush follows the same design guide as
[Still](https://github.com/vyeos/still/blob/main/docs/DESIGN.md), the image
viewer, [Reel](https://github.com/vyeos/reel) and
[Leaf](https://github.com/vyeos/leaf), and changes only the parts marked as
per-app: the accent and the brand mark. Like Leaf, it adds to the house for
what its content needs: a recordings sidebar, a transcript panel and a level
meter. This copy describes the rules as Hush uses them.

## Principles

1. **The recording is the interface.** The window is mostly the waveform.
   Chrome sits in two thin bars, top and bottom, with the recordings list
   and the transcript as panels that can be closed. In full screen the bars
   float and hide.
2. **Small and quiet.** 16 px icons in 30 px hit areas, 14 px text. Nothing
   competes with the waveform for attention. One accent color, used
   sparingly.
3. **Made, not generated.** No stock icon set, no system font, no default
   radius. The fonts are bundled and the icons are drawn for the app.
4. **Hardware, not web.** Think field recorders and broadcast gear: narrow
   type, thin lines, square corners, times and levels in a mono with a fixed
   width. The meter is a bar with a held peak and a clip light, like the
   front of a mixer, not a bouncing visualiser. No gradients, glows or glass.
5. **Everything has a key.** Every action has a shortcut. Tooltips name the
   shortcut, and `?` opens the full list. Keys shared with the sibling apps
   are the same in all of them (see Shared keys).
6. **One self-contained binary.** Icons, fonts and the speech engine are
   compiled in. Only the speech model is downloaded, and only when asked.

## Shared keys

Still, Reel, Leaf and Hush answer the same keys for the actions they share.
On macOS, Ctrl is Cmd.

| Action | Keys | Apps |
| --- | --- | --- |
| Full screen | `F` or `F11` | All |
| Leave full screen | `Esc`, once nothing else is open to close | All |
| Shortcuts panel | `?` | All |
| Settings | `Ctrl ,` | All |
| Zoom in / out | `Ctrl =` / `Ctrl -` | Still, Leaf, Hush |
| Fit (to window, the page, or the whole recording) | `Ctrl 0` | Still, Leaf, Hush |

Hush's own keys are single letters on the stage (`R` record, `Space` play,
`M` marker, `S` silences, `I` / `O` fades, `K` keep, `Del` cut) and Ctrl
for the rest. Single letters only work while the stage has focus, so typing
in the search or rename boxes never triggers them.

## Type

| Role | Face | Size | Notes |
| --- | --- | --- | --- |
| Interface text | Barlow Semi Condensed | 14 px | Regular. Medium on buttons, SemiBold for headings. |
| Numbers, file details, keys | Azeret Mono | 11.5–13 px | Times, lengths, levels in dB, sample rate, file size, keyboard keys. |
| Take time | Azeret Mono | 52 px | The one large number: the length of the take while it records. |
| Small labels | Barlow Semi Condensed | 12 px SemiBold, capitals, tracked | "READY TO RECORD", "SILENCE", "RECORDINGS", group headings. |
| Headline | Barlow Semi Condensed | 26–28 px SemiBold | At most one per screen. |

- Both fonts are under the SIL Open Font License, bundled in `assets/fonts`
  and registered at startup.
- **Windows quirk:** ask for `"Barlow"` on Windows and `"Barlow Semi
  Condensed"` elsewhere (see `src/theme.rs`).
- Tracked capitals are built letter by letter (`label()` in
  `src/ui/widgets.rs`).
- Sentence case everywhere except small labels. Short, plain copy: "Press R
  to record", "Nothing that long", "Removed 0:07 of silence in 6 places".

## Icons

Drawn for the app in a hairline style, in `assets/icons`.

- 24 × 24 view box, shown at 16 px, `stroke-width="1.5"`, square caps,
  mitred joins, no fill. Curves only where the object is round (the
  microphone, the headphones, the magnifier).
- Colors come from the element (`text_color`), never from the SVG.
- The window caption buttons are thinner still (1 px).
- **The app icon and brand mark** are the one filled shape: a waveform with
  no gap in it, eleven rounded bars rising to the middle and falling away,
  the recording with its silences taken out (`assets/brand/logo.svg`, and
  `icons/hush.svg` at 15 px in the accent). It sits on the charcoal tile
  the other apps share.

## Color

Cool charcoal surfaces with one cool accent, a soft violet. The neutrals are
the house's.

| Token | Hex | Use |
| --- | --- | --- |
| stage | `#111317` | Behind the waveform |
| chrome | `#1d2026` | Title bar, control bar, sidebars |
| elevated | `#262a32` | Panels, menus, tooltips |
| border | `#30353e` | Bar edges, dividers |
| border strong | `#3d434e` | Button and key outlines |
| hover | `#2a2e36` | Hover fill; the meter's loud zone |
| active | `#343a44` | Pressed fill |
| text | `#dce0e5` | Main text |
| text muted | `#a2a8b5` | Secondary text, idle icons, the waveform |
| text faint | `#6b7280` | Details, separators, hints |
| track | `#3a3f4a` | Meter and slider tracks |
| **accent** | `#a48cf0` | Playhead, selection, meter, recording state, primary button, labels. **Per app.** |
| accent hover | `#b8a4f4` | |
| accent subtle | accent at 14% | Selected chip and selection fill; what silence removal would cut |
| on accent | `#15101f` | Text on the accent |
| danger | `#c42b1c` | The clip light, a held peak near 0 dB, the close button's hover |

The accent marks state: "this is recording", "this is selected", "you are
here", "this will be cut". Red is kept for the one thing that must never be missed while
recording: the input clipped.

### Themes

The values above are **Charcoal**, the default. The Settings panel (`Ctrl
,`) offers Midnight, Graphite and the light Paper, and an accent on top of
any of them: Hush's own violet or one of the shared ones. A theme can apply
to every app or to this one only; a saved theme shows up in Still, Reel,
Leaf and Hush. Code never names a color: it calls `theme::*`, which reads the
theme in use.

## Shape and spacing

- The main window keeps the system's corner radius. Everything inside is
  nearly square: panels 4 px; buttons, tooltips and messages 3 px; chips,
  keys and meter bars 1–2 px.
- Title bar 34 px (38 px on macOS), control bar 44 px. Icon buttons are
  30 × 30 with a 16 px icon; primary and secondary buttons 32 px tall.
- The recordings list is 264 px wide, the transcript 320 px. Both can be
  closed (`Ctrl L`, `Ctrl T`) to give the waveform the whole width.
- Spacing steps: 2, 4, 6, 8, 10, 12, 16 px. Empty-state content sits at 9%
  from the left edge, not centered.

## Layout

```text
┌─ title bar: list toggle · mark · name · details ········ open · input · keys · settings ─┐
│ recordings │ ruler                                                        │ transcript  │
│ search     │ waveform: selection, silences, fades, joins, markers,        │ search      │
│ list       │ playhead                                                     │ paragraphs  │
│ folder     ├─ bar: edit, recording or silence ─────────────────────────────┤             │
└────────────┴───────────────────────────────────────────────────────────────┴─────────────┘
```

- **Title bar:** the recordings-list toggle, brand mark, name, then details
  in the mono (length, sample rate, channels, file size, "Edited"), then
  Open, Input, shortcuts and Settings, then the caption buttons.
- **Edit bar:** Record and Play, the position and length, then the tools
  (select all, cut, fade in, fade out, marker, silences, clean-up menu,
  undo), then the text buttons Save (accent while there are unsaved edits)
  and Export…; on the right the transcript toggle, zoom and full screen.
- **Recording bar** swaps in while a take records: stop, pause, marker, the
  take's time, the compact meter and monitoring, and the time left on the
  disk. The stage shows the take's length large, the device and format, and
  the last minute of waveform drawn as it arrives.
- **Silence bar** swaps in for `S`: the label, one control naming what
  counts as silence ("Below −45 dB · over 1 s · keep 0.25 s", a menu of the
  choices), what it would cut ("−0:07 · 6 cuts"), Cancel and Remove. The
  waveform shades each stretch to be cut in the accent wash with an accent
  line under it, and updates as the choices change.
- **The waveform** is drawn in the muted text color, a column per pixel. The
  selection is the subtle accent fill; fades draw their curve as a dotted
  line; a cut leaves a small tick at the join; markers are accent lines with
  their names along the top; the playhead is a 1 px accent line with a cap.
- **The Input panel** slides in from the right: the device menu, a status
  line (the device's level, or "software gain"), the level slider, the wide
  meter with its dB scale and clip light, Auto-set, monitoring, and the
  format chips (rate, channels, bit depth, stop after).
- **The level meter** reads −60 to 0 dBFS: the average as a solid accent
  bar, the peak lighter over it, the held peak as a tick (red near 0 dB),
  the loud zone above −12 dB faintly marked on the track, and the clip
  light, which stays on until clicked.
- **Empty state:** "READY TO RECORD" in the accent, the headline "Press R
  to record", one sentence naming the input, the primary Record button (`R`),
  Test input (`Ctrl I`) and Open (`Ctrl O`), and the Hush mark, large and
  faint, to the right.
- **Panels** (input, shortcuts, settings) slide over the stage from the
  right, with a scrim behind. **Dialogs** (unsaved edits, export) are Hush's
  own, never the system's, centered over a scrim.
- In full screen the bars float over the stage and hide after a moment of
  no mouse movement; they stay while a panel, menu or dialog is open or
  silences are being chosen.

## Motion

- Short and functional: 140–180 ms ease-out for messages, panels and the
  full-screen bars. Hover changes are instant.
- The meter and the live waveform move at 30 frames a second, only while
  the input is open; the playhead only while playing. Nothing animates when
  nothing is happening.
- One indeterminate loading line along the top edge while a file opens; a
  progress line while exporting or transcribing.

## States

Empty (ready to record), loading, error, recording and the main editing
state. Each of the first three uses the same pattern: accent label in
capitals, a headline, one line of explanation and one action.
