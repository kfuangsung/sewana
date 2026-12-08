//! Custom bodies for known tools, keyed by tool name.
//!
//! A renderer returns `None` to fall back to the generic arguments/result view, so it can
//! handle only the shapes it understands.

use std::{collections::HashMap, rc::Rc};

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled, Window,
    component::{ActiveTheme, IconName, h_flex, text::TextView, v_flex},
    div,
};
use serde_json::Value;
use sewana_store::{Thread, ToolCallState};

use crate::markdown::{fenced, lang_for_path};

pub type ToolRenderFn = Rc<dyn Fn(&ToolCallState, &Thread, &mut Window, &mut App) -> Option<AnyElement>>;

/// Tool name → custom card body.
#[derive(Clone, Default)]
pub struct ToolRenderers {
    map: HashMap<String, ToolRenderFn>,
}

impl ToolRenderers {
    /// The built-in renderers: Deep Agents' planning, file and subagent tools.
    pub fn with_defaults() -> Self {
        let mut renderers = ToolRenderers::default();
        renderers.register("write_todos", render_todos);
        renderers.register("write_file", render_write_file);
        renderers.register("edit_file", render_edit_file);
        renderers.register("read_file", render_path);
        renderers.register("ls", render_path);
        renderers.register("task", render_task);
        renderers
    }

    pub fn register(
        &mut self,
        tool: impl Into<String>,
        render: impl Fn(&ToolCallState, &Thread, &mut Window, &mut App) -> Option<AnyElement> + 'static,
    ) {
        self.map.insert(tool.into(), Rc::new(render));
    }

    pub fn get(&self, tool: &str) -> Option<ToolRenderFn> {
        self.map.get(tool).cloned()
    }
}

fn arg<'a>(call: &'a ToolCallState, args: &'a Value, key: &str) -> Option<&'a str> {
    let _ = call;
    args.get(key).and_then(Value::as_str)
}

/// A checklist; also used by the Plan panel.
pub fn todo_list(todos: &[Value], cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .gap_1()
        .children(todos.iter().map(|todo| {
            let content = todo.get("content").and_then(Value::as_str).unwrap_or_default().to_string();
            let status = todo.get("status").and_then(Value::as_str).unwrap_or("pending");
            let (icon, color) = match status {
                "completed" => (IconName::CircleCheck, theme.success),
                "in_progress" => (IconName::LoaderCircle, theme.info),
                _ => (IconName::Square, theme.muted_foreground),
            };
            h_flex().gap_2().items_start().child(div().pt_0p5().text_color(color).child(icon)).child(
                div()
                    .flex_1()
                    .text_sm()
                    .when_done(status == "completed", theme.muted_foreground)
                    .child(SharedString::from(content)),
            )
        }))
        .into_any_element()
}

trait DoneStyle: Styled + Sized {
    fn when_done(self, done: bool, color: gpui_kit::Hsla) -> Self {
        if done { self.line_through().text_color(color) } else { self }
    }
}
impl<T: Styled> DoneStyle for T {}

fn render_todos(call: &ToolCallState, _: &Thread, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let args = call.parsed_args()?;
    let todos = args.get("todos")?.as_array()?;
    Some(todo_list(todos, cx))
}

fn code_view(id: String, path: &str, code: &str) -> AnyElement {
    TextView::markdown(id, fenced(lang_for_path(path), code)).selectable(true).into_any_element()
}

fn path_label(path: &str, cx: &App) -> AnyElement {
    h_flex()
        .gap_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(IconName::FileText)
        .child(SharedString::from(path.to_string()))
        .into_any_element()
}

fn render_write_file(call: &ToolCallState, _: &Thread, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let args = call.parsed_args()?;
    let path = arg(call, &args, "file_path").or_else(|| arg(call, &args, "path"))?;
    let content = arg(call, &args, "content").unwrap_or_default();
    Some(
        v_flex()
            .gap_1()
            .child(path_label(path, cx))
            .child(code_view(format!("tool-{}-file", call.id), path, content))
            .into_any_element(),
    )
}

fn render_edit_file(call: &ToolCallState, _: &Thread, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let args = call.parsed_args()?;
    let path = arg(call, &args, "file_path").or_else(|| arg(call, &args, "path"))?;
    let old = arg(call, &args, "old_string").unwrap_or_default();
    let new = arg(call, &args, "new_string").unwrap_or_default();
    let diff: String =
        old.lines().map(|l| format!("-{l}\n")).chain(new.lines().map(|l| format!("+{l}\n"))).collect();
    Some(
        v_flex()
            .gap_1()
            .child(path_label(path, cx))
            .child(
                TextView::markdown(format!("tool-{}-diff", call.id), fenced("diff", &diff)).selectable(true),
            )
            .into_any_element(),
    )
}

fn render_path(call: &ToolCallState, _: &Thread, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let args = call.parsed_args()?;
    let path = arg(call, &args, "file_path").or_else(|| arg(call, &args, "path"))?;
    let result = call.result.clone().unwrap_or_default();
    Some(v_flex().gap_1().child(path_label(path, cx)).when_some_text(result, call).into_any_element())
}

trait ResultText: ParentElement + Sized {
    fn when_some_text(self, text: String, call: &ToolCallState) -> Self {
        if text.trim().is_empty() {
            self
        } else {
            let path = call
                .parsed_args()
                .and_then(|a| a.get("file_path").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            self.child(code_view(format!("tool-{}-result", call.id), &path, &text))
        }
    }
}
impl<T: ParentElement> ResultText for T {}

fn render_task(call: &ToolCallState, thread: &Thread, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let args = call.parsed_args()?;
    let description = arg(call, &args, "description")?;
    let kind = arg(call, &args, "subagent_type").unwrap_or("subagent");
    let theme = cx.theme();
    let status = call
        .spawned_subagent
        .as_deref()
        .and_then(|id| thread.subagent(id))
        .map(|s| crate::panels::subagent_status_label(&s.status));
    Some(
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(IconName::Bot)
                    .child(SharedString::from(kind.to_string()))
                    .children(status.map(SharedString::from)),
            )
            .child(div().text_sm().child(SharedString::from(description.to_string())))
            .into_any_element(),
    )
}
