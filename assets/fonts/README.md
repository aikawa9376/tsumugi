# Bundled fonts

The desktop interface uses Inter Variable (Latin, upright, weights 100–900)
from @fontsource-variable/inter, distributed under the [SIL OFL](Inter-OFL.txt).
The egui window reads static files instead: Inter-Regular.ttf and Inter-Bold.ttf
of the [Inter 4.1 release](https://github.com/rsms/inter/releases/tag/v4.1),
under the same licence.
Run `bash assets/fonts/update.sh --ui-only` to refresh them at the pinned versions.

Run `bash assets/fonts/update.sh` to refresh both Inter and
[JetBrains Mono Nerd Font Mono](JetBrainsMono.md). VERSION records the
Nerd Fonts release. See OFL.txt and LICENSE for its terms.
