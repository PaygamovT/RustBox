//! `tasks` (today's tasks with subtasks) and `tasknote` (the note next to them). Both show the
//! agent's feed `tasks`, so what an AI agent writes over MCP appears here. Tap ticks, a long
//! press edits, a vertical swipe scrolls.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::weather_personal::textinput;
use super::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};
use crate::core::layout::Rect;
use crate::ui::shapes::{color, line, polyline, rounded_rect};
use crate::ui::text::{Align, Weight};

const HEAD: f32 = 34.0;
const ROW: f32 = 32.0;
const SUB_ROW: f32 = 28.0;
const INDENT: f32 = 26.0;
const GREEN: [u8; 3] = [0x4a, 0xde, 0x80];
const AMBER: [u8; 3] = [0xfb, 0xbf, 0x24];

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("tasks", || Box::new(Tasks::default()));
    reg.register("tasknote", || Box::new(TaskNote));
}

fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if crate::core::i18n::lang() == "ru" { ru } else { en }
}

fn feed<'a>(w: &'a WidgetView) -> Option<&'a Value> {
    w.feed("tasks").map(|f| &f.data).filter(|d| d["tasks"].is_array())
}

/// One line of the list: a task, or a subtask under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub id: u64,
    pub sub: Option<u64>,
    pub title: String,
    pub done: bool,
    pub daily: bool,
    /// "2/3" on a task with subtasks.
    pub count: String,
    /// The last subtask of its task (ends the branch).
    pub last: bool,
}

pub fn lines(data: &Value) -> Vec<Line> {
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut out = Vec::new();
    for t in data["tasks"].as_array().into_iter().flatten() {
        let Some(id) = t["id"].as_u64() else { continue };
        let subs = t["subs"].as_array().cloned().unwrap_or_default();
        let ticked = subs.iter().filter(|s| s["done"] == true).count();
        out.push(Line {
            id,
            sub: None,
            title: text(&t["title"]),
            done: t["done"] == true,
            daily: t["daily"] == true,
            count: if subs.is_empty() { String::new() } else { format!("{ticked}/{}", subs.len()) },
            last: false,
        });
        for (i, s) in subs.iter().enumerate() {
            out.push(Line {
                id,
                sub: s["id"].as_u64(),
                title: text(&s["title"]),
                done: s["done"] == true,
                daily: false,
                count: String::new(),
                last: i + 1 == subs.len(),
            });
        }
    }
    out
}

/// Where the lines from `offset` on go inside `body` (only whole rows).
fn place(body: Rect, lines: &[Line], offset: usize) -> Vec<(usize, Rect)> {
    let mut y = body.y;
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate().skip(offset) {
        let h = if l.sub.is_some() { SUB_ROW } else { ROW };
        if y + h > body.bottom() + 0.5 {
            break;
        }
        out.push((i, Rect::new(body.x, y, body.w, h)));
        y += h;
    }
    out
}

/// What the editor saves: the first line is the title, further lines are (new) subtasks. An
/// empty text deletes; `target` is `None` for a new task.
pub fn edit_result(target: Option<(u64, Option<u64>)>, text: &str) -> Value {
    let mut rows = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = rows.next();
    let rest: Vec<&str> = rows.collect();
    let (action, mut args) = match (target, first) {
        (None, None) => return Value::Null,
        (None, Some(t)) => ("tasks.add", json!({ "title": t, "subtasks": rest })),
        (Some((id, _)), None) => ("tasks.delete", json!({ "id": id })),
        (Some((id, _)), Some(t)) => ("tasks.edit", json!({ "id": id, "title": t, "subtasks": rest })),
    };
    if let Some(sub) = target.and_then(|t| t.1) {
        args["sub"] = json!(sub);
    }
    json!({ "$action": action, "args": args })
}

fn open_editor(w: &WidgetView, title: &str, text: String, target: Option<(u64, Option<u64>)>) {
    textinput::open(textinput::Request {
        page: w.page.to_string(),
        widget: w.widget.id.clone(),
        title: title.into(),
        text,
        multiline: true,
        max_len: 1500,
        finish: Box::new(move |t| edit_result(target, &t)),
    });
}

#[derive(Default)]
struct Tasks {
    offset: usize,
    /// The inner rectangle of the last frame, for hit tests.
    area: Option<Rect>,
}

impl Tasks {
    fn body(r: Rect) -> Rect {
        Rect::new(r.x, r.y + HEAD, r.w, (r.h - HEAD).max(0.0))
    }

    fn plus(r: Rect) -> Rect {
        Rect::new(r.right() - 36.0, r.y - 8.0, 44.0, 34.0)
    }
}

impl WidgetImpl for Tasks {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        self.area = Some(r);
        let title = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or(tr("Сегодня", "Today"));
        cx.fonts.draw_aligned(title, r.x, r.y + 13.0, r.w * 0.55, 15.0, Align::Left, Weight::Bold, cx.fg());
        let plus = Self::plus(r);
        let (px, py) = (r.right() - 9.0, plus.y + 16.0);
        line(px - 7.0, py, px + 7.0, py, 2.0, cx.accent());
        line(px, py - 7.0, px, py + 7.0, 2.0, cx.accent());

        let Some(data) = feed(w) else {
            cx.fonts.draw_aligned(tr("Жду компьютер…", "Waiting for the PC…"), r.x, r.y + r.h / 2.0, r.w, 13.0, Align::Center, Weight::Regular, cx.muted());
            return;
        };
        let all = lines(data);
        let done = all.iter().filter(|l| l.done).count();
        let head = format!("{done} / {}", all.len());
        cx.fonts.draw_aligned(&head, r.x, r.y + 13.0, r.w - 30.0, 12.0, Align::Right, Weight::Regular, cx.muted());
        rounded_rect(Rect::new(r.x, r.y + 23.0, r.w, 4.0), 2.0, cx.track());
        if done > 0 {
            let part = r.w * done as f32 / all.len() as f32;
            rounded_rect(Rect::new(r.x, r.y + 23.0, part.max(4.0), 4.0), 2.0, color(GREEN));
        }
        if all.is_empty() {
            cx.fonts.draw_aligned(tr("Нажмите + или попросите агента", "Tap + or ask your agent"), r.x, r.y + r.h / 2.0 + 14.0, r.w, 13.0, Align::Center, Weight::Regular, cx.muted());
            return;
        }
        self.offset = self.offset.min(all.len() - 1);
        let shown = place(Self::body(r), &all, self.offset);
        for (i, row) in &shown {
            let l = &all[*i];
            let sub = l.sub.is_some();
            let size = if sub { 13.0 } else { 15.0 };
            let side = if sub { 15.0 } else { 18.0 };
            let x = if sub { row.x + INDENT } else { row.x };
            let mid = row.y + row.h / 2.0;
            if sub {
                // the branch from the task above to this subtask
                let stem = row.x + 8.0;
                line(stem, row.y - 2.0, stem, if l.last { mid } else { row.bottom() }, 1.5, cx.track());
                line(stem, mid, x - 5.0, mid, 1.5, cx.track());
            }
            let b = Rect::new(x, mid - side / 2.0, side, side);
            if l.done {
                rounded_rect(b, 5.0, color(GREEN));
                polyline(&[(b.x + side * 0.22, b.y + side * 0.52), (b.x + side * 0.42, b.y + side * 0.72), (b.x + side * 0.78, b.y + side * 0.3)], 2.0, color(cx.pal.bg));
            } else {
                rounded_rect(b, 5.0, cx.muted());
                rounded_rect(Rect::new(b.x + 1.5, b.y + 1.5, side - 3.0, side - 3.0), 4.0, color(cx.pal.bg));
            }
            let note = if l.daily { format!("{}  {}", tr("каждый день", "daily"), l.count) } else { l.count.clone() };
            let note_w = if note.is_empty() { 0.0 } else { cx.fonts.width(&note, 11.0, Weight::Regular) + 8.0 };
            let tx = b.right() + 9.0;
            let room = (row.right() - tx - note_w).max(10.0);
            let col = if l.done { cx.muted() } else { cx.fg() };
            let weight = if sub { Weight::Regular } else { Weight::Bold };
            cx.fonts.draw_aligned(&l.title, tx, mid + size * 0.36, room, size, Align::Left, weight, col);
            if l.done {
                let tw = cx.fonts.width(&l.title, size, weight).min(room);
                line(tx, mid, tx + tw, mid, 1.2, cx.muted());
            }
            if !note.is_empty() {
                cx.fonts.draw_aligned(note.trim(), row.x, mid + 4.0, row.w, 11.0, Align::Right, Weight::Regular, cx.muted());
            }
        }
        // a thin bar at the edge shows that there is more to swipe to
        if shown.len() < all.len() {
            let body = Self::body(r);
            let h = (body.h * shown.len() as f32 / all.len() as f32).max(14.0);
            let y = body.y + (body.h - h) * self.offset as f32 / (all.len() - shown.len()).max(1) as f32;
            rounded_rect(Rect::new(rect.right() - 5.0, y.min(body.bottom() - h), 3.0, h), 1.5, cx.track());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let r = self.area?;
        if Self::plus(r).contains(pos.x, pos.y) {
            open_editor(w, tr("Новая задача · следующие строки — подзадачи", "New task · more lines are subtasks"), String::new(), None);
            return None;
        }
        let all = lines(feed(w)?);
        let (i, _) = place(Self::body(r), &all, self.offset).into_iter().find(|(_, row)| row.contains(pos.x, pos.y))?;
        let l = &all[i];
        let mut args = json!({ "id": l.id, "done": !l.done });
        if let Some(s) = l.sub {
            args["sub"] = json!(s);
        }
        Some(Action::with_args("tasks.toggle", args))
    }

    fn on_long_press(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let all = lines(feed(w)?);
        let (i, _) = place(Self::body(self.area?), &all, self.offset).into_iter().find(|(_, row)| row.contains(pos.x, pos.y))?;
        let l = &all[i];
        let title = if l.sub.is_some() {
            tr("Подзадача · пустой текст удаляет", "Subtask · empty text deletes")
        } else {
            tr("Задача · пусто удаляет, новые строки — подзадачи", "Task · empty deletes, more lines add subtasks")
        };
        open_editor(w, title, l.title.clone(), Some((l.id, l.sub)));
        None
    }

    fn on_swipe(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        let all = lines(feed(cx.view)?);
        let body = Self::body(self.area?);
        match dir {
            SwipeDir::Up if place(body, &all, self.offset).last().is_some_and(|(i, _)| i + 1 < all.len()) => {
                self.offset += 3;
            }
            SwipeDir::Down => self.offset = self.offset.saturating_sub(3),
            _ => {}
        }
        None
    }
}

struct TaskNote;

impl WidgetImpl for TaskNote {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let note = feed(w).map(|d| d["note"].clone()).unwrap_or(Value::Null);
        let text = note["text"].as_str().unwrap_or("");
        rounded_rect(Rect::new(rect.x, rect.y + 10.0, 3.0, rect.h - 20.0), 1.5, color(AMBER));
        cx.fonts.draw_aligned(tr("Заметка", "Note"), r.x, r.y + 13.0, r.w * 0.6, 14.0, Align::Left, Weight::Bold, color(AMBER));
        if text.is_empty() {
            cx.fonts.draw_aligned(tr("Нажмите или попросите агента", "Tap or ask your agent"), r.x, r.y + r.h / 2.0 + 8.0, r.w, 12.0, Align::Center, Weight::Regular, cx.muted());
            return;
        }
        if note["by"] == "agent" {
            cx.fonts.draw_aligned(tr("от агента", "from agent"), r.x, r.y + 13.0, r.w, 11.0, Align::Right, Weight::Regular, cx.muted());
        }
        let mut y = r.y + 36.0;
        for l in cx.fonts.wrap(text, 14.0, r.w, Weight::Regular) {
            if y > r.bottom() {
                break;
            }
            cx.fonts.draw(&l, r.x, y, 14.0, Weight::Regular, cx.fg());
            y += 19.0;
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let text = feed(w)?["note"]["text"].as_str().unwrap_or("").to_string();
        textinput::open(textinput::Request {
            page: w.page.to_string(),
            widget: w.widget.id.clone(),
            title: tr("Заметка", "Note").into(),
            text,
            multiline: true,
            max_len: 2000,
            finish: Box::new(|t| json!({ "$action": "tasks.note", "args": { "text": t } })),
        });
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Value {
        json!({ "tasks": [
            { "id": 1, "title": "A", "subs": [{ "id": 2, "title": "a", "done": true }, { "id": 3, "title": "b" }] },
            { "id": 4, "title": "B", "done": true, "daily": true, "subs": [] },
        ]})
    }

    #[test]
    fn lines_flatten_the_tree_and_only_whole_rows_show() {
        let l = lines(&doc());
        assert_eq!(l.len(), 4);
        assert_eq!((l[0].count.as_str(), l[1].sub, l[2].last, l[3].daily), ("1/2", Some(2), true, true));
        let shown = place(Rect::new(0.0, 0.0, 200.0, ROW + SUB_ROW + 1.0), &l, 0);
        assert_eq!(shown.len(), 2);
        assert_eq!(place(Rect::new(0.0, 0.0, 200.0, 500.0), &l, 2)[0].0, 2);
    }

    #[test]
    fn edited_text_becomes_an_action() {
        assert_eq!(edit_result(None, " "), Value::Null);
        assert_eq!(edit_result(None, "T\n x \n"), json!({ "$action": "tasks.add", "args": { "title": "T", "subtasks": ["x"] } }));
        assert_eq!(edit_result(Some((1, Some(2))), ""), json!({ "$action": "tasks.delete", "args": { "id": 1, "sub": 2 } }));
        assert_eq!(edit_result(Some((1, None)), "N")["$action"], "tasks.edit");
    }
}
