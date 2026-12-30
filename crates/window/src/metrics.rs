use dioxus::prelude::{document, spawn};
pub(crate) use tsumugi_window_shared::metrics::Start;
pub use tsumugi_window_shared::metrics::cli;

pub(crate) fn after_dispatch(m: tsumugi_window_shared::metrics::Measurement) {
    let handled = m.handled();
    spawn(async move {
        // A suspended animation callback could otherwise count time spent hidden.
        let frame = document::eval(
            r#"
                return new Promise(resolve => {
                    let first, second;
                    function finish(visible) {
                        document.removeEventListener("visibilitychange", hidden);
                        cancelAnimationFrame(first);
                        cancelAnimationFrame(second);
                        resolve(visible);
                    }
                    function hidden() { if (document.hidden) finish(false); }
                    if (document.hidden) finish(false);
                    else {
                        document.addEventListener("visibilitychange", hidden);
                        first = requestAnimationFrame(() => {
                            second = requestAnimationFrame(() => finish(!document.hidden));
                        });
                    }
                });
            "#,
        );
        if let Ok(true) = frame.join::<bool>().await {
            handled.painted(crate::build::build());
        }
    });
}
