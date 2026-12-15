use crate::{display::icon, library::Categories};
use base64::{engine::general_purpose::STANDARD, Engine};
use dewey_core::CategoryId;
use dioxus_native::prelude::*;
use std::sync::LazyLock;

static LOGO: LazyLock<String> = LazyLock::new(|| {
    let png = include_bytes!("../assets/Logo.png");
    format!("data:image/png;base64,{}", STANDARD.encode(png))
});

#[component]
pub fn Sidebar(
    categories: Categories,
    category: Signal<Option<CategoryId>>,
    on_select: EventHandler<Option<CategoryId>>,
) -> Element {
    let sidebar = match &*categories.read() {
        Some(Ok(cats)) => {
            rsx! {
                button {
                    class: nav_style(category().is_none()),
                    onclick: move |_| on_select.call(None),
                    {icon("library")}
                    "All files"
                }
                div { class: "mx-3 my-3 border-t border-slate-300" }
                for cat in cats.iter().cloned() {
                    button {
                        class: nav_style(category() == Some(cat.id)),
                        onclick: move |_| on_select.call(Some(cat.id)),
                        {icon(&cat.icon)}
                        span { class: "truncate", "{cat.name}" }
                    }
                }
            }
        }
        Some(Err(e)) => rsx! { p { class: "text-rose-800", "Cannot reach the daemon: {e}" } },
        None => rsx! { p { "Connecting..." } },
    };
    rsx! {
        nav { class: "flex flex-col gap-1 w-52 shrink-0 overflow-auto bg-[#edf6f4] text-slate-800 p-4",
            img {
                class: "self-center shrink-0 w-36 max-w-full h-auto mt-1 mb-5",
                src: LOGO.as_str(),
                alt: "Dewey the Digital Librarian",
            }
            {sidebar}
        }
    }
}

fn nav_style(active: bool) -> &'static str {
    if active {
        "shelf bg-teal-200 text-slate-900 font-semibold"
    } else {
        "shelf text-slate-700 hover:bg-teal-100"
    }
}
