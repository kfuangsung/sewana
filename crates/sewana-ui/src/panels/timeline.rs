//! Runs, their steps and tool calls, with durations.

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled,
    component::{ActiveTheme, StyledExt, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
};
use sewana_store::{RunStatus, Stamp, Thread};

fn duration(start: &Stamp, end: Option<&Stamp>) -> Option<String> {
    let ms = end?.at_ms?.checked_sub(start.at_ms?)?;
    Some(if ms < 1000 { format!("{ms} ms") } else { format!("{:.1} s", ms as f64 / 1000.0) })
}

/// LangChain names a middleware hook's graph node `<Middleware>.<hook>`, e.g.
/// `TodoListMiddleware.after_model`. Real Deep Agents runs emit several per model call, all
/// near-instant plumbing, so the timeline leaves them out.
fn is_middleware_step(name: &str) -> bool {
    name.split_once('.').is_some_and(|(owner, hook)| owner.ends_with("Middleware") && !hook.is_empty())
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
                .children(run.steps.iter().filter(|step| !is_middleware_step(&step.name)).map(|step| {
                    row(
                        format!("step {}", step.name),
                        duration(&step.started, step.finished.as_ref()),
                        theme.muted_foreground,
                        step.subagent_run_id.is_some(),
                    )
                }))
                .children(calls.iter().map(|call| {
                    row(
                        format!("tool {}", call.name),
                        duration(&call.started, call.finished.as_ref()),
                        theme.foreground,
                        call.subagent_run_id.is_some(),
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

/// One timeline line; subagent work is indented under the run's own.
fn row(label: String, took: Option<String>, color: gpui_kit::Hsla, nested: bool) -> impl IntoElement {
    h_flex()
        .map(|el| if nested { el.pl_6() } else { el.pl_3() })
        .gap_2()
        .text_xs()
        .text_color(color)
        .child(div().flex_1().truncate().child(SharedString::from(label)))
        .child(SharedString::from(took.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::is_middleware_step;

    #[test]
    fn middleware_steps_are_recognised() {
        assert!(is_middleware_step("TodoListMiddleware.after_model"));
        assert!(is_middleware_step("PatchToolCallsMiddleware.before_agent"));
        assert!(is_middleware_step("_ParentNotifierMiddleware.after_agent"));
        assert!(!is_middleware_step("model"));
        assert!(!is_middleware_step("tools"));
        assert!(!is_middleware_step("fetch.docs"));
        assert!(!is_middleware_step("Middleware"));
    }
}
