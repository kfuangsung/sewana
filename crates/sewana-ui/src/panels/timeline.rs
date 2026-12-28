//! Runs, their steps and tool calls, with durations.

use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled,
    component::{ActiveTheme, StyledExt, h_flex, v_flex},
    div,
    prelude::FluentBuilder,
};
use sewana_core::TokenUsage;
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
                .children(usage_label(&run.usage).map(|label| {
                    div().pl_3().text_xs().text_color(theme.muted_foreground).child(SharedString::from(label))
                }))
        }))
        .children(chat_total(thread).map(|label| {
            div()
                .pt_2()
                .border_t_1()
                .border_color(theme.border)
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(SharedString::from(format!("This chat: {label}")))
        }))
        .into_any_element()
}

/// `1,234 tokens (1,000 in, 234 out) · model`, from what the agent reported.
fn usage_label(usage: &[TokenUsage]) -> Option<String> {
    let sum = |get: fn(&TokenUsage) -> Option<u64>| usage.iter().filter_map(get).sum::<u64>();
    let (input, output) = (sum(|u| u.input_tokens), sum(|u| u.output_tokens));
    // Not every provider sends a total.
    let total =
        sum(|u| u.total_tokens.or_else(|| Some(u.input_tokens.unwrap_or(0) + u.output_tokens.unwrap_or(0))));
    if total == 0 {
        return None;
    }
    let mut label = format!("{} tokens", thousands(total));
    if input > 0 && output > 0 {
        label.push_str(&format!(" ({} in, {} out)", thousands(input), thousands(output)));
    }
    let mut models: Vec<&str> = usage.iter().filter_map(|u| u.model.as_deref()).collect();
    models.sort_unstable();
    models.dedup();
    if !models.is_empty() {
        label.push_str(&format!(" · {}", models.join(", ")));
    }
    Some(label)
}

/// The usage of all runs, when more than one reported any.
fn chat_total(thread: &Thread) -> Option<String> {
    let runs: Vec<_> = thread.runs.iter().filter(|r| usage_label(&r.usage).is_some()).collect();
    if runs.len() < 2 {
        return None;
    }
    usage_label(&runs.iter().flat_map(|r| r.usage.clone()).collect::<Vec<_>>())
}

fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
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
    use super::{is_middleware_step, usage_label};
    use sewana_core::TokenUsage;

    #[test]
    fn usage_adds_up_with_or_without_a_total() {
        let usage = |input, output, total, model: &str| TokenUsage {
            input_tokens: input,
            output_tokens: output,
            total_tokens: total,
            model: Some(model.into()),
            ..TokenUsage::default()
        };
        assert_eq!(usage_label(&[]), None);
        assert_eq!(usage_label(&[TokenUsage::default()]), None);
        assert_eq!(
            usage_label(&[
                usage(Some(1200), Some(34), None, "a"),
                usage(Some(1000), Some(6), Some(1006), "b")
            ]),
            Some("2,240 tokens (2,200 in, 40 out) · a, b".into())
        );
        assert_eq!(usage_label(&[usage(None, None, Some(7), "a")]), Some("7 tokens · a".into()));
    }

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
