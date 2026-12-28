//! Embedding Sewana's chat and workspace panel in your own GPUI app.
//!
//! `cargo run -p sewana-ui --example embed` opens a window that replays a recorded
//! LangGraph conversation. A real app feeds events from `sewana-transport` (or its own
//! client) the same way.

use gpui_kit::{component::h_flex, *};
use sewana_core::Event;
use sewana_store::Thread;
use sewana_ui::{ChatEvent, ChatView, SidePanel, ThreadModel, ToolRenderers};

struct Embedded {
    chat: Entity<ChatView>,
    panel: Entity<SidePanel>,
    _subscription: Subscription,
}

impl Embedded {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = cx.new(|_| ThreadModel::new(Thread::new("thread-1")));

        // Custom card body for one tool; return None to fall back to arguments/result.
        let mut renderers = ToolRenderers::with_defaults();
        renderers.register("get_weather", |call, _thread, _window, _cx| {
            let args = call.parsed_args()?;
            let city = args.get("city")?.as_str()?.to_string();
            Some(div().child(format!("Weather for {city}")).into_any_element())
        });

        let chat = cx.new(|cx| ChatView::new(model.clone(), renderers, window, cx));
        let panel = cx.new(|cx| SidePanel::new(model.clone(), cx));

        // The views never touch the network: they tell you what the user did.
        let subscription = cx.subscribe(&chat, |_, _, event: &ChatEvent, _| match event {
            ChatEvent::Send(text) => println!("send {text:?}: add the user message, start a run"),
            ChatEvent::Cancel => println!("cancel the run"),
            ChatEvent::Answer { interrupt_id, approved } => {
                println!("resume {interrupt_id} with approved={approved}")
            }
            // Edit, retry, branch: only after `chat.set_rewindable(true, cx)`.
            _ => {}
        });

        // As events arrive, apply them in batches (e.g. one per channel drain).
        let events: Vec<(Event, Option<u64>)> =
            include_str!("../../../conformance/golden/langgraph/tool_call.jsonl")
                .lines()
                .filter_map(|line| Event::from_json(line).ok())
                .map(|event| (event, None))
                .collect();
        model.update(cx, |model, cx| model.apply_batch(&events, cx));

        Embedded { chat, panel, _subscription: subscription }
    }
}

impl Render for Embedded {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .child(div().flex_1().h_full().child(self.chat.clone()))
            .child(div().w(px(360.)).h_full().child(self.panel.clone()))
    }
}

fn main() {
    gpui_kit::application().with_assets(sewana_ui::Assets).run(|cx| {
        gpui_kit::init(cx);
        let options = WindowOptions::default();
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| Embedded::new(window, cx)))
            .expect("open window");
    });
}
