use dioxus::prelude::*;

use tsumugi_core::standing::Tone;

use crate::icons::{Icon, IconView};

/// How something stands, as an icon coloured by `class`, such as
/// `state-glyph run`, told in words by `title` when the pointer is over it.
#[component]
pub fn StateGlyph(
    class: String,
    icon: Icon,
    #[props(default = 14)] size: u32,
    #[props(default)] title: Option<String>,
) -> Element {
    rsx! {
        span { class: "{class}", title, IconView { icon, size } }
    }
}

/// The `class` of a [`StateGlyph`] drawn in `tone`, as the tone is told by
/// [`Tone::class`] everywhere.
pub fn glyph_class(tone: Tone) -> &'static str {
    match tone {
        Tone::Working => "state-glyph run",
        Tone::Attention => "state-glyph wait",
        Tone::Done => "state-glyph done",
        Tone::Error => "state-glyph fail",
        Tone::Dropped => "state-glyph dropped",
        Tone::Idle => "state-glyph idle",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glyph_is_coloured_by_the_class_of_its_tone() {
        for tone in [
            Tone::Working,
            Tone::Attention,
            Tone::Done,
            Tone::Error,
            Tone::Dropped,
            Tone::Idle,
        ] {
            assert_eq!(glyph_class(tone), format!("state-glyph {}", tone.class()));
        }
    }
}
