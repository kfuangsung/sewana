//! Runs, their steps and tool calls, with durations.

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled,
    component::{ActiveTheme, StyledExt, h_flex, v_flex},
    div,
};
use sewana_store::{RunStatus, Stamp, Thread};

fn duration(start: &Stamp, end: Option<&Stamp>) -> Option<String> {
    let ms = end?.at_ms?.checked_sub(start.at_ms?)?;
    Some(if ms < 1000 { format!("{ms} ms") } else { format!("{:.1} s", ms as f64 / 1000.0) })
}

pub fn render(thread: &Thread, cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .gap_4()
        .children(thread.runs.iter().enumerate().map(|(n, run)| {
            let (label, color) = match &run.status {
                RunStatus::Running => ("running", theme.info),
                RunStatus::Succeeded => ("done", theme.success),
                RunStatus::Interrupted => ("waiting for you", theme.warning),
                RunStatus::Cancelled => ("stopped", theme.muted_foreground),
                RunStatus::Failed { .. } => ("failed", theme.danger),
            };
            let calls: Vec<_> =
                thread.tool_calls.iter().filter(|c| c.run_id.as_deref() == Some(&run.id)).collect();
            let tokens: u64 = run.usage.iter().filter_map(|u| u.total_tokens).sum();
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .text_sm()
                        .child(div().font_semibold().child(SharedString::from(format!("Run {}", n + 1))))
                        .child(div().text_color(color).child(label))
                        .child(div().text_xs().text_color(theme.muted_foreground).child(SharedString::from(
                            duration(&run.started, run.finished.as_ref()).unwrap_or_default(),
                        ))),
                )
                .children(run.steps.iter().map(|step| {
                    row(
                        format!("step {}", step.name),
                        duration(&step.started, step.finished.as_ref()),
                        theme.muted_foreground,
                    )
                }))
                .children(calls.iter().map(|call| {
                    row(
                        format!("tool {}", call.name),
                        duration(&call.started, call.finished.as_ref()),
                        theme.foreground,
                    )
                }))
                .children((tokens > 0).then(|| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(SharedString::from(format!("{tokens} tokens")))
                }))
        }))
        .into_any_element()
}

fn row(label: String, took: Option<String>, color: gpui_kit::Hsla) -> impl IntoElement {
    h_flex()
        .pl_3()
        .gap_2()
        .text_xs()
        .text_color(color)
        .child(div().flex_1().truncate().child(SharedString::from(label)))
        .child(SharedString::from(took.unwrap_or_default()))
}
