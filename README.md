# event-window

Generic live-event overlay for OBS (browser source). A standalone Rust bridge
connects to the Cockatiel engine as a `connection` module, receives relayed
`EventUpdate` messages, and broadcasts them as JSON over a local plain-TCP
WebSocket. A single self-contained HTML page (`web/index.html`) renders a
cycling, state-styled event card. No HTTP server — OBS loads the page via
`file://`.

Event producers publish `EventUpdate`s through the engine's generic event
registry; the engine stamps `source` / `source_instance_uuid7`, stores the
current event set, and replays it to a newly connected window module. This
module never publishes events and never expects `EventSync` from the engine.

## Command

`cargo run --release` (launched by the engine supervisor; manifest:
`capabilities: connection`, `autostart: true`).

The module only reacts to `AuthVerify` (answers with its current auth token),
`EventUpdate` (merged into the display map), `Shutdown` (exits), and
defensively echoes/acks any `MessagePreProcess` / `MessageInProcess` /
`MessagePostProcess` it might receive. It reconnects to the engine with
exponential backoff; the engine replays current events on the new connection, so
the module re-sends nothing.

## Files

| File | Purpose |
|------|---------|
| `src/main.rs` | engine connection loop, event dispatch, browser server startup |
| `src/engine.rs` | engine WebSocket write handle, auth-verify reply, stage echo/ack helpers |
| `src/events.rs` | event map keyed by `(source, event_id)` with revision/instance/removal/staleness rules |
| `src/model.rs` | `EventUpdate` → JSON frames (`hello`/`events`/`event`/`event_remove`/`status`) |
| `src/hub.rs` | shared event store + broadcast channel between engine and browsers |
| `src/server.rs` | local plain-TCP WebSocket listener for OBS browser sources |
| `src/config.rs` | `config.json` `module_specific` parsing + backfill |
| `src/themes.rs` | theme slug sanitization + `web/themes/*.css` discovery |
| `web/index.html` | transparent cycling overlay (load via `file://` in OBS) |
| `web/style.css` | rem-only styling, `--ck-*` theme token fallbacks, state animations |
| `web/themes/*.css` | matching copy of every web-chat theme (tokens, loaded after `style.css`) |
| `web/themes-ui/*.css` | per-theme event-window UI adapters generated from each web-chat theme's structure rules (loaded after `web/themes/<slug>.css`) |
| `web/assets/0001-0012.gif` | tail-mask asset referenced by copied themes |
| `config.json` | engine connection settings + `module_specific` browser/display settings |
| `default-event_window_config.json` | reference copy of the `module_specific` defaults |

## Config

Top-level `config.json` fields are the engine connection address used by
`CockatielClient::connect("config.json")`:

| Key | Default | Meaning |
|-----|---------|---------|
| `ip` / `port` | `127.0.0.1` / `9734` | engine WebSocket address |
| `module_name` | `event-window` | module name registered with the engine |
| `position` / `priority` | `4` / `100` | connection-stage metadata |

Settings live under `module_specific` and are backfilled in place when missing
(unknown/top-level keys are preserved):

| Key | Default | Meaning |
|-----|---------|---------|
| `listen_ip` / `listen_port` | `127.0.0.1` / `9741` | browser overlay WebSocket listener (separate from the engine address) |
| `event_stale_secs` | `180` | drop an event from display after this many seconds without an update |
| `cycle_secs` | `8` | seconds each event card stays on screen when multiple events exist |
| `max_events` | `20` | maximum visible events kept in the cycle (priority then receive-time order) |
| `reconnect_base_secs` | `1` | initial engine reconnect backoff |
| `reconnect_max_secs` | `30` | maximum engine reconnect backoff |
| `theme` | `"default"` | web-chat theme slug (`web/themes/<slug>.css`); unknown/invalid slugs fall back to `default`. When web-chat's `web_chat_config.json` is adjacent (or `COCKATIEL_WEB_CHAT_CONFIG`), the event window follows its `theme`, `theme_mode` and `font_scale` live |
| `theme_mode` | `"dark"` | `"dark"` or `"light"` overlay variant |
| `font_scale` | `1.0` | root font scale (clamped `0.5`–`3.0`); all sizes are `rem` |
| `vote_bar_color_a` | `"#00ffff"` | left/option-A vote bar color (`#rgb`, `#rrggbb` or `#rrggbbaa`); mixed per theme with `--ck-accent` |
| `vote_bar_color_b` | `"#006464"` | right/option-B vote bar color; mixed per theme with `--ck-accent-2` |

The browser connects to `ws://127.0.0.1:9741/` by default. Optional query
overrides on the page URL: `?port=<n>`, `?host=<host>`, `?theme=<slug>`,
`?mode=dark|light`, and `?font_scale=<number>`. Query values win over the
config sent in the `hello` frame.

## Themes

The event card consumes the same `--ck-*` token contract as the web-chat
overlay (`--ck-font`, `--ck-fg`, `--ck-muted`, `--ck-accent`,
`--ck-accent-2`, `--ck-head-bg`/`--ck-head-fg`, `--ck-body-bg`/`--ck-body-fg`,
`--ck-name-fg`, `--ck-border`/`--ck-border-width`, `--ck-radius`,
`--ck-radius-sm`, `--ck-shadow`, `--ck-badge-*`, `--ck-platform-*`,
`--ck-donation-*`, `--ck-command-*`, `--ck-rank-*`, `--ck-flag-key`), with
built-in dark/light fallbacks in `web/style.css`.

`web/themes/` mirrors every web-chat theme (one `<slug>.css` per web-chat
theme, including `default.css`; `_template.css` is not shipped). Each theme
drives dark/light via `:root[data-mode="dark"|"light"]`.

`web/themes-ui/` mirrors the same slugs with event-window adaptations of each
theme's structural UI rules (`chat-message` → `.ew-card`, `message-head` →
`.ew-head`, `message-body` → `.ew-body`, `username` → `.ew-title`, headers,
badges, chips and status chrome), so theme-specific shapes, textures, pseudo
elements and animations apply to the overlay card and prediction HUD. Card
seed attributes (`data-msg-shape`, `data-user-shape`, `data-head-color`,
`data-pattern`) unlock the same per-shape/pattern variants used by web-chat
themes.

`web/index.html` links web-chat's local fonts CSS by relative path
(`../../cockatiel_module-web_chat-rs/web/assets/fonts/fonts.css`) so bundled
font families render when the sibling module is present, and falls back to
generic families otherwise. Everything stays `file://` safe (no HTTP server,
no network font/CDN requests).

## OBS setup

1. Add a **Browser** source → check **Local file** → point it at
   `modules/cockatiel_module-event_window-rs/web/index.html`.
2. Keep the page background transparent (default in OBS); the overlay renders a
   single event card at 98% viewport width/height (1% margin on every side)
   and passes mouse input through.
3. Start the engine; the module autostarts and listens on `listen_ip:listen_port`.
   If the engine is down or disconnects, a small status pill appears in the top
   right and hides again once connected. The overlay reconnects to the bridge
   with exponential backoff (0.5 s → 10 s).

## Event wire contract

Browser frames are JSON objects with a `type` discriminator:

- `{"type":"hello","config":{listen_ip,listen_port,event_stale_secs,cycle_secs,max_events,theme,theme_mode,font_scale,vote_bar_color_a,vote_bar_color_b}}`
- `{"type":"events","events":[...]}` — ordered snapshot sent on connect
- `{"type":"event","event":{...}}` — live update
- `{"type":"event_remove","source":"...","event_id":"..."}` — live removal
- `{"type":"status","connected":bool,"detail":"..."}` — engine connection state

Each event object:

```json
{
  "event_id": "evt-1",
  "source": "events",
  "source_instance_uuid7": "019...",
  "revision": 3,
  "state": "active",
  "priority": 5,
  "title": "Poll",
  "markdown": "**Who wins?**",
  "blocks": [ { "type": "bar", "segments": [ { "label": "Yes", "value": 12 } ] } ],
  "schema_version": 1,
  "removed": false,
  "received_at_ms": 1760000000000
}
```

If `blocks_json` is empty, `blocks` is `[]`. If it is malformed or not a JSON
array, `blocks` is `[]` and the original string is included as `blocks_raw`;
the markdown body is still rendered.

### States

`active`, `paused`, `closed`, `resolved`, `cancelled`, `expired`, `error`.
Unknown/unspecified states never pass the engine validation; the bridge and
overlay map them defensively to `error`.

### Identity, revision, and staleness

- Display/removal key: `(source, event_id)`.
- Same `source_instance_uuid7`: strictly older `revision` is ignored; equal or
  newer replaces the stored event.
- A changed `source_instance_uuid7` replaces the stored event regardless of
  revision.
- `removed: true` deletes the key and emits `event_remove`.
- Each accepted event stores `received_at_ms` (epoch ms). The overlay drops an
  event locally when no update arrives within `event_stale_secs`; the bridge
  also excludes stale events from snapshots.
- On engine reconnect the bridge keeps its map and accepts the engine's replayed
  events (refreshing `received_at_ms`); events removed while disconnected age
  out via the stale timer.

### Scene counter
A small faded `current/total` indicator (e.g. `1/1`, `1/4`) renders in the
bottom-right of the card, reflecting the current position in the cycling event
list.

### Ordering and cycling

Known non-stale events are ordered by `priority` descending, then
`received_at_ms` descending (ties: source, event id), capped at `max_events`.
The overlay advances to the next event every `cycle_secs` when more than one
event is visible; a single event stays on screen. Closed/resolved/cancelled
events remain visible (with state styling) until removed or stale; every state
keeps its values visible.

## Supported blocks

Rendered inside the card below the safe markdown body; unknown block types are
skipped (markdown remains).

| `type` | Fields | Rendering |
|--------|--------|-----------|
| `bar` | `segments:[{label,value}]`, optional `total`, `label`, `hidden` | horizontal multi-segment bar with labels + values; widths use `value/total` or `value/sum`. `hidden:true` renders a neutral bar with `?` in the middle (used for hidden two-option polls) |
| `bar_list` | `items:[{label,value,hidden?}]`, optional `hidden`, `label` | label / bar / value rows; hidden rows show a neutral equal-width bar and `?` instead of the value. Multi-option polls (3+) remain `bar_list`; two-option polls are head-to-head `bar`s |
| `countdown` | `ends_at_ms`, optional `label` | live `m:ss` / `h:mm:ss` remaining, recomputed every 250 ms; shows `0:00` when expired |
| `badge` | `label` | inline pill |
| `list` | `items:[string \| {text,label,value}]` | bulleted list |
| `key_value` | `items:[{key,value}]` | key/value rows |
| `image` | `url` (`http`/`https` only), optional `caption`/`alt`/`label` | contained image; unsafe schemes are ignored |
| `prediction` | see below | dedicated prediction HUD (two-option head-to-head or multi-option ranked race) with radial phase timer, vote hints, hidden-count mystery state and winner celebration; rendered cards skip sibling legacy `bar`/`bar_list` blocks and legacy `markdown` to avoid duplicate text |

### Fancy animated cards & prediction HUD

All event cards share a polished animated treatment: an animated gradient
border ring, staggered entrance reveals, a shine-swept title, animated state
badge, gradient bars with moving shine/grow-in fills, bar-list row entrances,
countdown urgency pulses and hidden-bar shimmer. Two-segment generic `bar`
blocks get split styling with a small `VS` marker. Unknown blocks and safe
markdown still render exactly as before.

Events with a `prediction` block, or with `source === "predictions"`, use the
prediction card styling (a header ribbon with a live/closed indicator and the
existing state pill + scene counter). When a `prediction` block is present its
dedicated HUD is rendered and sibling legacy `bar`/`bar_list` blocks are
skipped (other block types still render):

```json
{
  "type": "prediction",
  "options": [{"label": "Yes", "value": 12}, {"label": "No", "value": null}],
  "total": 24,
  "hidden": false,
  "multi": false,
  "fixed_wager": true,
  "fixed_amount": 100,
  "min_wager": 100,
  "max_wager": 10000,
  "created_at_ms": 1760000000000,
  "vote_secs": 60,
  "expire_secs": 30,
  "vote_ends_at_ms": 1760000060000,
  "expires_at_ms": 1760000090000,
  "winner_index": -1,
  "status": "open",
  "closed_reason": "none",
  "refunded": false,
  "double_down": true
}
```

- Layout: the card fills 98% of the viewport (`#stage` pads 1vh/1vw), with a
  flex-column card/body so header and body fill the space; body overflow is
  hidden-scrollbar-safe and stays `pointer-events: none`.
- Two options (`options.length === 2`): left/right contenders with labels,
  `!vote <label>` command hints above each side, counts and percentages, leader
  highlight, a high-contrast glowing `VS` medallion plus a centered `VS` pill
  over the split bar, and the total votes centered beneath the bar. Multi-option
  (`3+`): ranked race rows with rank medals, proportional bars, count +
  percentage, leader/winner highlighting and centered total votes beneath the
  race.
- Radial phase timer in the top-right of the prediction HUD: a conic-gradient
  ring with the phase label to its left (`voting ends in:` while
  `now < vote_ends_at_ms`, then `prediction expires in:` until
  `expires_at_ms`, then a minimal `expired`/`closed` state). Ring progress is
  remaining / phase duration; time uses the largest relevant unit only
  (`1hr`, `47min`, `47sec`). Missing timestamps derive from
  `created_at_ms` + `vote_secs` / `expire_secs` when possible and hide the
  timer otherwise. Updated every 250 ms by the shared timer loop. Legacy
  `ev.markdown` is not rendered in prediction cards.
- Hidden counts (`hidden: true` or `value: null`) render neutral shimmering
  mystery bars with `?` instead of leaking values; a `Counts hidden` chip and
  `Total votes: ?` are shown.
- Meta chips cover wagers (`Wager min: X, max: Y`, or `Fixed wager: X`), `Multi`
  and a fancy animated `2× DOUBLE DOWN` badge.
- Resolved winners get a glow/crown/`Winner` badge, dimmed losers and a capped
  canvas confetti burst fired once per resolved event revision. Cancelled,
  expired and closed-no-winner states show subdued refund/closed notes without
  celebrating; `refunded: true` adds a refund note.
- Missing/partial prediction fields (or old events with only legacy
  `bar`/`bar_list`) fall back gracefully: option labels/values are borrowed
  from the legacy blocks when needed, and events without a `prediction` block
  render the enhanced generic bars.
- Vote bar colors are configurable (`vote_bar_color_a` / `vote_bar_color_b`,
  defaults `#00ffff` / `#006464`) and mixed per theme with
  `color-mix(in oklab, var(--ew-vote-a) 78%, var(--ck-accent))` and
  `var(--ck-accent-2)`, so the bars stay vibrant by default while adapting to
  every web-chat theme and dark/light mode. Other colors derive from `--ck-*`
  tokens.
- Titles are split safely into word spans with staggered pop/shine/float
  animation; `prefers-reduced-motion: reduce` disables all animations/
  transitions in CSS and skips confetti/requestAnimationFrame effects in JS;
  confetti timers/canvas are cleaned up when a card is replaced or removed.

### Safe markdown

The overlay escapes all HTML first, then supports paragraphs / line breaks,
`**bold**`, `*italic*` / `_italic_`, `` `inline code` ``, simple `- ` / `* `
lists, and `[text](url)` links restricted to `http`/`https` with
`rel="noopener noreferrer nofollow"`. Raw HTML and scripts are never injected.

## Assumptions / limitations

- Read-only: the overlay accepts no browser commands (no auth/login/images/
  avatar server) and does not control events.
- The overlay uses system fallback fonts and no network requests except explicit
  `image` block URLs.
- While the window module is disconnected, events removed upstream are not
  known until they age out via `event_stale_secs`.
- TUI and term-chat renderers for this schema are separate, still-open work.

## Build / tests

`cargo test --all-targets` and `cargo clippy --all-targets` in this directory.
