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
    Some(duration_label(ms))
}

fn duration_label(ms: u64) -> String {
    if ms < 1000 { format!("{ms} ms") } else { format!("{:.1} s", ms as f64 / 1000.0) }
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

/// What the last answer took: `2.4 s · 3 tool calls · 1,234 tokens (…) · model`. An answer that
/// stopped for approvals spans several runs; the time spent waiting for the user is left out.
pub fn last_answer_label(thread: &Thread) -> Option<String> {
    let last = thread.runs.last().filter(|run| !run.is_running())?;
    let earlier = thread.runs[..thread.runs.len() - 1].iter().rev();
    let runs: Vec<_> =
        std::iter::once(last).chain(earlier.take_while(|r| r.status == RunStatus::Interrupted)).collect();
    let took = |r: &&sewana_store::RunState| r.finished?.at_ms?.checked_sub(r.started.at_ms?);
    let mut parts = Vec::new();
    match &last.status {
        RunStatus::Failed { code: Some(code), .. } if code == "cancelled" => {
            parts.push("stopped".to_string())
        }
        RunStatus::Failed { .. } => parts.push("failed".into()),
        RunStatus::Cancelled => parts.push("stopped".into()),
        RunStatus::Interrupted => parts.push("waiting for you".into()),
        RunStatus::Running | RunStatus::Succeeded => {}
    }
    parts.push(duration_label(runs.iter().filter_map(took).sum()));
    let in_runs = |id: Option<&str>| runs.iter().any(|r| Some(r.id.as_str()) == id);
    match thread.tool_calls.iter().filter(|c| in_runs(c.run_id.as_deref())).count() {
        0 => {}
        1 => parts.push("1 tool call".into()),
        n => parts.push(format!("{n} tool calls")),
    }
    parts.extend(usage_label(&runs.iter().flat_map(|r| r.usage.clone()).collect::<Vec<_>>()));
    Some(parts.join(" · "))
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
    use super::{is_middleware_step, last_answer_label, usage_label};
    use sewana_core::{Event, TokenUsage};
    use sewana_store::Thread;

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
    fn the_last_answer_spans_its_approvals_but_not_the_wait() {
        let mut thread = Thread::new("t");
        assert_eq!(last_answer_label(&thread), None);
        let mut apply = |at: u64, event: &str| {
            thread.apply_at(&Event::from_json(event).expect("event"), Some(at));
            last_answer_label(&thread)
        };
        apply(0, r#"{"type":"RUN_STARTED","threadId":"t","runId":"old"}"#);
        apply(9_000, r#"{"type":"RUN_FINISHED","threadId":"t","runId":"old"}"#);
        assert_eq!(apply(10_000, r#"{"type":"RUN_STARTED","threadId":"t","runId":"a"}"#), None);
        apply(10_500, r#"{"type":"TOOL_CALL_START","toolCallId":"c","toolCallName":"delete"}"#);
        apply(10_600, r#"{"type":"TOOL_CALL_END","toolCallId":"c"}"#);
        let paused = apply(
            11_000,
            r#"{"type":"RUN_FINISHED","threadId":"t","runId":"a","outcome":{"type":"interrupt","interrupts":[{"id":"i","reason":"tool_call"}]}}"#,
        );
        assert_eq!(paused.as_deref(), Some("waiting for you · 1.0 s · 1 tool call"));
        apply(60_000, r#"{"type":"RUN_STARTED","threadId":"t","runId":"b"}"#);
        let done = apply(
            62_500,
            r#"{"type":"RUN_FINISHED","threadId":"t","runId":"b","usage":[{"inputTokens":1000,"outputTokens":20,"model":"m"}]}"#,
        );
        assert_eq!(done.as_deref(), Some("3.5 s · 1 tool call · 1,020 tokens (1,000 in, 20 out) · m"));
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
