// Previews of the task list and the note shared with the AI agent (feed `tasks`).
import { registerPreview } from '/editor/render.js';

const data = (ctx) => ctx.feed('tasks')?.data;
const box = (done) => `<span style="flex:none;width:1em;height:1em;border-radius:.25em;border:2px solid ${done ? '#4ade80' : '#8b93a1'};background:${done ? '#4ade80' : 'transparent'}"></span>`;
const row = (ctx, t, sub) => `<div style="display:flex;gap:.5em;align-items:center;${sub ? 'margin-left:.45em;padding-left:1em;border-left:2px solid #313845;font-size:.9em;' : 'font-weight:600;'}padding-top:.3em">${box(t.done)}
  <span style="min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;${t.done ? 'text-decoration:line-through;opacity:.55' : ''}">${ctx.esc(t.title)}</span></div>`;

registerPreview('tasks', (w, ctx) => {
  const d = data(ctx);
  if (!d) return '<div class="pv-center pv-sub">Loading...</div>';
  const rows = (d.tasks || []).flatMap((t) => [row(ctx, t), ...t.subs.map((s) => row(ctx, s, true))]);
  return `<div style="flex:1;min-width:0;overflow:hidden;font-size:min(6cqh,4cqw)">
    <div class="pv-label">${ctx.esc(w.options.title || 'Сегодня')}</div>
    ${rows.join('') || '<div class="pv-sub">Нажмите + на телефоне или попросите агента</div>'}</div>`;
});

registerPreview('tasknote', (w, ctx) => {
  const text = data(ctx)?.note?.text;
  return `<div style="flex:1;min-width:0;overflow:hidden;font-size:min(6cqh,7cqw)">
    <div class="pv-label" style="color:#fbbf24">Заметка</div>
    <div style="white-space:pre-wrap">${text ? ctx.esc(text) : '<span class="pv-sub">Пусто</span>'}</div></div>`;
});
