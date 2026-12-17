# Widget catalogue groups

Each `*.json` file here is one JSON array of widget definitions (the same shape as `GET /api/widgets`, see
docs/PROTOCOL.md section 7). `build.rs` picks up every file automatically; the core types stay in
`src/template.rs`. Rules, checked by `catalogue_groups_are_well_formed`:

- one file per feature group (e.g. `time.json`, `weather.json`), so parallel work never edits the same file;
- a widget type may be defined in exactly one place;
- `category` must be one of the eight original categories; `w/h >= 1`, `min_w <= w`, `min_h <= h`.

Example:

```json
[
  { "type": "stopwatch", "name": "Stopwatch", "category": "Time", "icon": "⏱", "desc": "Counts up.",
    "w": 3, "h": 2, "min_w": 2, "min_h": 1,
    "options": [ { "key": "laps", "kind": "bool", "default": true } ],
    "feeds": [], "actions": [] }
]
```
