# Editor manual end-to-end steps

No Playwright npm package is installed on the dev machine, so there is no automated browser script;
these steps were run by hand in a Chromium-based browser against the mock agent.

Start: `cargo run -p rustbox-editor --bin editor_dev` then open <http://127.0.0.1:8765/>.
(The same page is served by the real agent on its local listener.)

1. Load: header shows "Agent live", PC name, ports, Wi-Fi off, `rev 1`; no console errors.
   The Live preview shows the Home page with moving numbers and a chart.
2. Add widget when full: click a palette item on the full Home page -> toast "No free space".
3. Select + delete: click the Ping tile, press Delete -> it disappears from grid and preview, "Unsaved changes" appears.
4. Move: drag a Stat tile sideways; it snaps to cells, never overlaps (it stays on the last valid cell and
   its border turns red while blocked). Preview follows live.
5. Resize: drag the bottom-right corner handle; same snapping/collision rules; x/y/w/h fields update.
   Typing a W that overlaps/leaves the grid is rejected with a toast and the old value restored.
6. Options: select a Stat tile and change `metric`; select a Chart and toggle `metrics`; select a Clock and
   toggle the bool options. Preview updates immediately.
7. Theme: change accent/background colours and radius/gap; preview and the Gauge arcs reflect them.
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
