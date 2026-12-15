//! A GPUI program: a window with a counter, a list and a few styled boxes. bench/incremental.py times its builds
//! (cold, and after an edit of `fn main`); it is not run (it opens a window).

use gpui::{
    App, Bounds, Context, SharedString, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use gpui_platform::application;

struct Counter {
    title: SharedString,
    count: usize,
    items: Vec<SharedString>,
}

impl Counter {
    fn new(title: &str) -> Counter {
        let items = ["alpha", "beta", "gamma", "delta"].iter().map(|s| SharedString::from(*s)).collect();
        Counter { title: title.to_string().into(), count: 0, items }
    }

    fn swatch(color: u32) -> impl IntoElement {
        div().size_8().bg(rgb(color)).border_1().border_dashed().rounded_md().border_color(gpui::white())
    }
}

impl Render for Counter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .bg(rgb(0x202830))
            .size(px(480.0))
            .justify_center()
            .items_center()
            .text_xl()
            .text_color(rgb(0xffffff))
            .child(format!("{}: {}", self.title, self.count))
            .child(
                div()
                    .id("increment")
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .bg(rgb(0x3060c0))
                    .child("+1")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.count += 1;
                        cx.notify();
                    })),
            )
            .child(div().flex().flex_col().gap_1().children(self.items.iter().map(|item| div().child(item.clone()))))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(Counter::swatch(0xe04040))
                    .child(Counter::swatch(0x40c040))
                    .child(Counter::swatch(0x4040e0)),
            )
    }
}

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(480.), px(480.0)), cx);
        cx.open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |_, cx| {
            cx.new(|_| Counter::new("Clicks"))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
