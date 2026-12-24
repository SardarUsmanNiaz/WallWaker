# Brand

<img src="../assets/brand/icon.svg" alt="The Wallwaker icon" width="120">

**Wallwaker** wakes your wall up. The icon is a strip of wallpaper folded into a W, with the sun
coming up behind it. Both W's in the word are drawn with that same wave.

Write the name as one word with one capital: Wallwaker.

## Files

| File in `assets/brand` | Use it for |
|:--|:--|
| `logo-on-light.svg`, `logo-on-dark.svg` | The full logo. The sun rises once when it loads, unless the reader has asked for less motion |
| `icon.svg` | The icon alone, 40 pixels and up |
| `icon-small.svg` | The icon at 32 pixels and below. The W is thicker and the sun is bigger |
| `mark.svg` | One colour, for places that already have colours of their own, such as the app's title bar |
| `word-on-dark.svg` | The word alone |

After changing a drawing, run `python tools/make_brand.py` to rebuild the icon files and the
installer pictures.

## Colours

| | Name | Hex | Where |
|:--|:--|:--|:--|
| ![](https://img.shields.io/badge/-%20-FF7A45?style=flat-square) | Sun | `#FF7A45` | The one bright accent. Use it sparingly |
| ![](https://img.shields.io/badge/-%20-FFD08A?style=flat-square) | First light | `#FFD08A` | The shaded folds, glow |
| ![](https://img.shields.io/badge/-%20-FFF4E0?style=flat-square) | Paper | `#FFF4E0` | The lit folds, text on dark |
| ![](https://img.shields.io/badge/-%20-1F7F83?style=flat-square) | Morning sky | `#1F7F83` | Top of the sky |
| ![](https://img.shields.io/badge/-%20-0E3F49?style=flat-square) | Deep water | `#0E3F49` | Text on light |
| ![](https://img.shields.io/badge/-%20-08262E?style=flat-square) | Before dawn | `#08262E` | Dark backgrounds |

The app itself doesn't use these. It takes its colours from the wallpaper.

## Lettering

The other letters come from [Outfit](https://github.com/Outfitio/Outfit-Fonts) SemiBold, which is
free under the Open Font License. Use Outfit for headlines next to the logo.
