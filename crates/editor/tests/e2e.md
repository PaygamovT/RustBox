# Editor manual end-to-end steps

Run the model tests with `node --test crates/editor/tests/model.test.mjs` on Node 22 or later.
Use a Chromium-based browser against the mock agent for the following checks.

Start: `cargo run -p rustbox-editor --bin editor_dev` then open <http://127.0.0.1:8765/>.
(The same page is served by the real agent on its local listener.)

1. Check the connection indicator and PC name. Hover the name to see the ports.
   The Home page has one editable live preview. Toggle Preview to hide editing controls and use Escape to return.
   Check that selecting a widget in the sidebar selects the corresponding tile.
   Move a tile on a blank page. Undo once to restore its starting position and redo once to reapply the drag.
2. Add widget when full: click a palette item on the full Home page -> toast "No free space".
3. Select + delete: click the Ping tile, press Delete -> it disappears from grid and preview, "Unsaved changes" appears.
4. Move: drag a Stat tile sideways; it snaps to cells, never overlaps (it stays on the last valid cell and
   its border turns red while blocked). Preview follows live.
5. Resize: drag the bottom-right corner handle; same snapping/collision rules; x/y/w/h fields update.
   Typing a W that overlaps/leaves the grid is rejected with a toast and the old value restored.
6. Options: select a Stat tile and change `metric`; select a Chart and toggle `metrics`; select a Clock and
   toggle the bool options. Preview updates immediately.
7. Theme: Settings > Appearance: change accent/background colours and radius/gap; preview and the Gauge arcs reflect them.
   Also: card style buttons, font select and the wallpaper chooser update the preview strip; the language select switches
   the whole editor (try `ar`: the layout mirrors) and marks the draft as changed; page look (right column) gives one page
   its own accent/tint. Settings > Phones lists the paired phones (rename on blur/Enter, revoke needs a second click);
   Secrets lists/adds/deletes names; Import / export downloads, loads (validated, draft only) and resets the config.
8. Pages: Add (template dialog incl. Blank), rename (double-click or pencil, Enter/Esc), duplicate, move up/down,
   delete (click twice; the last page cannot be deleted).
9. Save: Save -> toast, `rev` increments, dirty marker clears. Revert discards edits.
   Overlap/server-side errors appear in the red banner (e.g. edit `PUT /api/config` payload by hand with curl
   to compare messages).
10. Wi-Fi: tick "Allow phones over Wi-Fi", note "Pair a phone" is disabled until saved; Save, click it ->
    dialog with QR, 6-digit code, check string `AB-12-CD`, countdown; the mock "phone" claims after ~6 s and the
    dialog shows "Phone paired successfully". Close during countdown posts `/api/pair/cancel`.
11. Reload with unsaved changes -> browser "Leave site?" prompt.
12. Kill editor_dev -> chip turns to "Reconnecting..." / "Stream stalled"; restart -> recovers by itself.

## Protocol v2 additions (wave 0)

Start `EDITOR_DEV_KINDS=1 cargo run -p rustbox-editor --bin editor_dev` and open
<http://127.0.0.1:8765/?dev=1> (the `?dev=1` flag shows `hidden` widgets such as `demo-counter`;
`EDITOR_DEV_KINDS=1` adds a dev-only `kinds-demo` widget with one option of every kind; it can be
edited but not saved, the protocol catalogue does not know it).

13. Palette: widgets are grouped under the catalogue categories (Time, Computer, Layout, ...), each with icon,
    name and description. Without `?dev=1` the Layout/demo-counter entry is absent. Typing in the search box
    filters by name/type/description ("gau" -> only Gauge, "zzz" -> "No widget matches.").
14. Min size: add `kinds-demo` (min 2x2) to a blank page; typing W=1 gives a toast and restores the value,
    dragging the corner never shrinks it below 2x2, arrow keys with Shift likewise.
15. Option kinds (`kinds-demo`): enum/bool/multi/number/text/color/url/time render the right controls;
    `mode=custom` reveals "Custom text" (`when`), `simple` hides it; number 50 shows "expected a number <= 10",
    empty shows "expected a number" (value not applied); list rows can be added, moved and removed; the `page`
    dropdown lists current pages; labels and help text come from the definition.
16. Secrets: in "API token" pick "New secret...", enter name + value, Save secret -> the dropdown now selects the
    name, the password field is cleared, the value appears nowhere in the DOM or in `GET /api/secrets`
    (names only). Delete (click twice) removes it and clears the option.
17. demo-counter: on a blank page add "Demo counter" -> preview says it waits for feed "demo" and the panel
    footer shows `demo waiting - save the config to start this feed`. Save: the preview counter shows `0` with
    a rising `rev`, the footer says `ok`. "Test action: demo.bump" prints `{"ok": true, "data": {"n": 1}}` and the
    preview number follows at once. Reload: the page and widget persist.
18. Widget data: for widgets without options (or with `?dev=1`) a collapsed "Widget data (JSON)" box loads
    `GET /api/widget-data/<page>/<widget>`; invalid JSON is rejected inline; a PUT from elsewhere (curl) updates the
    box through the `widget_data` SSE event unless it has unsaved edits.
19. Add page dialog lists every template with its widget types as chips ("Gauge x3", ...).
20. New preview module: drop `assets/widgets/<group>.js` calling `registerPreview(type, fn)`, rebuild;
    it appears in `/editor/widgets/index.json` and renders; widgets with no preview show a neutral placeholder.

## Exact preview (needs `tools/build-panel` before building the agent)

21. Open the real agent's editor: the picture in the phone frame is the panel itself (same letters, icons and graphs as on
    the phone); the handles lie exactly over the widgets. Move and resize as in steps 4 and 5: the panel follows.
22. Add a Weather widget and type a city, do not save: within a second it shows that city's weather, and its feed is "ok".
23. Press Preview: swipe changes the page (also in the list on the left), a tap on CPU opens the page with the programs, a
    drag scrolls it, the cross closes it. A tap on a button says once that nothing is sent to the computer.
24. Start Chrome with `--disable-3d-apis`: the old drawn preview appears, the console says why.
