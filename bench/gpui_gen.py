#!/usr/bin/env python3
"""Generate a gpui application of N views, for bench/gpui_bench.py.

usage: python3 bench/gpui_gen.py N DIR [--crates K]

Each view is what a gpui app is made of: a stateful view (`impl Render`) with a click listener, hover styles, a
`.when(..)` and a list of stateless components (`#[derive(IntoElement)]` + `impl RenderOnce`, gpui-macros' derive).
src/main.rs opens one window whose root view holds every view as an `AnyView`, in a scrolling column. With
BENCH_QUIT set, the app quits after its first frame and prints how many views rendered, so a build can be checked
under Xvfb (`xvfb-run -a target/debug/gpui-app`): `views rendered: N`.

--crates K puts the views in K library crates of a workspace (views_0 .. views_{K-1}) instead of modules of the app
crate: the layout that keeps rustc's incremental builds small in large gpui apps (Zed has ~200 crates).

The app's Cargo.toml pins gpui 0.3.0 and gpui_platform 0.3.0 with its x11 and wayland backends; cratebench/gpui/Cargo.lock pins every other crate, and
is copied next to it (every generated app has the same graph; with --crates, `cargo metadata --offline` then adds the
members to it).
"""
import argparse
import os
import shutil
import subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOCK = os.path.join(ROOT, "cratebench/gpui/Cargo.lock")

# (gpui_platform's Linux backends are features, off by default: without them the app gets the headless platform)
DEPS = 'gpui = "=0.3.0"\ngpui_platform = { version = "=0.3.0", features = ["x11", "wayland"] }\n'

VIEW = """use gpui::{{App, Context, Hsla, IntoElement, SharedString, Window, div, prelude::*, rgb}};
use std::sync::atomic::Ordering;

#[derive(IntoElement)]
pub struct Badge{k} {{
    label: SharedString,
    active: bool,
}}

impl RenderOnce for Badge{k} {{
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {{
        div()
            .px_2()
            .rounded_md()
            .text_sm()
            .when(self.active, |d| d.bg(rgb(0x2266aa)))
            .child(self.label)
    }}
}}

pub struct View{k} {{
    count: usize,
    title: SharedString,
    items: Vec<SharedString>,
}}

impl View{k} {{
    pub fn new() -> Self {{
        Self {{
            count: 0,
            title: "View {k}".into(),
            items: (0..3).map(|i| SharedString::from(format!("item {{i}}"))).collect(),
        }}
    }}

    fn color(&self) -> Hsla {{
        if self.count % 2 == 0 {{ gpui::green() }} else {{ gpui::red() }}
    }}
}}

impl Render for View{k} {{
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {{
        {counter}.fetch_add(1, Ordering::Relaxed);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .border_1()
            .border_color(rgb(0x444444))
            .child(
                div()
                    .text_color(self.color())
                    .child(format!("{{}}: {{}}", self.title, self.count)),
            )
            .children(self.items.iter().enumerate().map(|(i, item)| Badge{k} {{
                label: item.clone(),
                active: i == self.count % 3,
            }}))
            .child(
                div()
                    .id("inc{k}")
                    .px_2()
                    .bg(gpui::blue())
                    .hover(|s| s.bg(gpui::black()))
                    .child("+1")
                    .on_click(cx.listener(|this, _, _, cx| {{
                        this.count += 1;
                        cx.notify();
                    }})),
            )
    }}
}}
"""

MAIN = """{mods}use gpui::{{
    AnyView, App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
}};
use gpui_platform::application;
use std::sync::atomic::{{AtomicUsize, Ordering}};

pub static RENDERED: AtomicUsize = AtomicUsize::new(0);

struct Root {{
    views: Vec<AnyView>,
    frames: usize,
}}

impl Render for Root {{
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {{
        self.frames += 1;
        if self.frames == 1 && std::env::var_os("BENCH_QUIT").is_some() {{
            cx.on_next_frame_quit();
        }}
        div()
            .id("root")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .bg(rgb(0x202020))
            .text_color(rgb(0xffffff))
            .children(self.views.iter().cloned())
    }}
}}

trait QuitAfterFrame {{
    fn on_next_frame_quit(&mut self);
}}

impl QuitAfterFrame for Context<'_, Root> {{
    fn on_next_frame_quit(&mut self) {{
        self.defer(|cx| {{
            {report}
            cx.quit();
        }});
    }}
}}

fn main() {{
    application().run(|cx: &mut App| {{
        println!("started");
        let bounds = Bounds::centered(None, size(px(800.), px(600.0)), cx);
        cx.open_window(
            WindowOptions {{
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            }},
            |_, cx| {{
                cx.new(|cx| {{
                    let mut views = Vec::new();
                    {collect}
                    Root {{ views, frames: 0 }}
                }})
            }},
        )
        .detach();
        cx.activate(true);
    }});
}}
"""


def views_mod(ks, own_static):
    """The module that declares views ks and collects them (`all`); with own_static, the counter of renders too."""
    out = "".join(f"pub mod v{k};\n" for k in ks)
    out += "\npub fn all(cx: &mut gpui::App, views: &mut Vec<gpui::AnyView>) {\n    use gpui::AppContext;\n"
    out += "".join(f"    views.push(cx.new(|_| v{k}::View{k}::new()).into());\n" for k in ks)
    out += "}\n"
    if own_static:
        out += "\npub static RENDERED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);\n"
    return out


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def generate(n, out, crates=0):
    if os.path.exists(out):
        shutil.rmtree(out)
    os.makedirs(out)
    if crates:
        groups = [list(range(n))[i::crates] for i in range(crates)]
        groups = [sorted(g) for g in groups if g]
        members = [f"views_{i}" for i in range(len(groups))]
        cargo = '[workspace]\nmembers = [".", ' + ", ".join(f'"{m}"' for m in members) + ']\nresolver = "3"\n\n'
        cargo += '[package]\nname = "gpui-app"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n' + DEPS
        cargo += "".join(f'{m} = {{ path = "{m}" }}\n' for m in members)
        write(os.path.join(out, "Cargo.toml"), cargo)
        for m, ks in zip(members, groups):
            write(os.path.join(out, m, "Cargo.toml"),
                  f'[package]\nname = "{m}"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\ngpui = "=0.3.0"\n')
            write(os.path.join(out, m, "src/lib.rs"), views_mod(ks, True))
            for k in ks:
                write(os.path.join(out, m, f"src/v{k}.rs"), VIEW.format(k=k, counter="crate::RENDERED"))
        collect = "\n                    ".join(f"{m}::all(cx, &mut views);" for m in members)
        total = " + ".join(f"{m}::RENDERED.load(Ordering::Relaxed)" for m in members)
        report = f'println!("views rendered: {{}}", {total});'
        main = MAIN.format(mods="", collect=collect, report=report)
        # (the app's own static is unused in this layout)
        main = main.replace("pub static RENDERED: AtomicUsize = AtomicUsize::new(0);\n", "")
        main = main.replace("use std::sync::atomic::{AtomicUsize, Ordering};", "use std::sync::atomic::Ordering;")
    else:
        cargo = '[package]\nname = "gpui-app"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n' + DEPS
        write(os.path.join(out, "Cargo.toml"), cargo)
        write(os.path.join(out, "src/views/mod.rs"), views_mod(range(n), False))
        for k in range(n):
            write(os.path.join(out, f"src/views/v{k}.rs"), VIEW.format(k=k, counter="crate::RENDERED"))
        report = 'println!("views rendered: {}", RENDERED.load(Ordering::Relaxed));'
        main = MAIN.format(mods="mod views;\n\n", collect="views::all(cx, &mut views);", report=report)
    write(os.path.join(out, "src/main.rs"), main)
    shutil.copy(LOCK, os.path.join(out, "Cargo.lock"))
    if crates:
        # The workspace's members join the lock: cargo adds them and keeps every pinned version
        subprocess.run(["cargo", "metadata", "--offline", "-q", "--format-version", "1"], cwd=out, check=True,
                       stdout=subprocess.DEVNULL)
    return out


def view_file(app, k, crates=0):
    """The source file of view k in an app generated with these arguments."""
    if crates:
        return os.path.join(app, f"views_{k % crates}", f"src/v{k}.rs")
    return os.path.join(app, f"src/views/v{k}.rs")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("n", type=int)
    ap.add_argument("dir")
    ap.add_argument("--crates", type=int, default=0)
    a = ap.parse_args()
    generate(a.n, a.dir, a.crates)
    print(a.dir)


if __name__ == "__main__":
    main()
