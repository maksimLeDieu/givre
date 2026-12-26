# Licences

Givre is made of Arch Linux and CachyOS packages, which keep their own licences, and of the four packages described here.

## Made for Givre
Copyright 2026, the authors of Givre. GPL-3.0-or-later, except where a line below or the file itself says otherwise.
Commands, settings, texts, start-up animation, wallpapers, icons drawn for Givre, Centre Givre, the assistant and the other applications.
The sources that go with the programs are in `/usr/share/givre/sources`.

## Programs of others, changed
| Program | Licence | What is changed |
|---|---|---|
| cosmic-comp, cosmic-files, cosmic-notifications, cosmic-panel, cosmic-applets, cosmic-edit, cosmic-term (System76, https://github.com/pop-os) | GPL-3.0-only | the `.patch` files in `/usr/share/givre/sources` |
| the power menu, made from an applet of cosmic-applets; the themes, with code of cosmic-settings | GPL-3.0-only | `givre-arret.tgz` and `themes.tgz` in the same folder |
| pop-launcher (System76) | MPL-2.0 | `pop-launcher.patch` |
| the installer Calamares, only in the image for a USB stick | GPL-3.0-or-later | `mot-de-passe-disque.py`: a password for the disk has 8 signs at least |
| libcosmic (System76) | MPL-2.0 | `libcosmic-givre.patch`, `libcosmic-touches.patch` |
| iced (Héctor Ramón and the Iced contributors) and smithay-clipboard | MIT | `iced-givre.patch`, `iced-bureau.patch`, `smithay-clipboard-givre.patch` |

`/usr/share/givre/sources/LISEZMOI-sources.txt` gives the version each patch applies to, where to take it, and how to build it.
The Rust libraries compiled into the programs are listed in `bibliotheques-rust.txt`, beside this file, with their licences.

## Pictures and data
| What | From | Licence |
|---|---|---|
| one-colour signs and some shapes of the icons | Microsoft Fluent UI System Icons, Copyright (c) 2020 Microsoft Corporation | MIT |
| drawings of some marks | devicon, Copyright (c) 2015 konpa | MIT |
| drawings of some marks | Papirus icon theme, Papirus Development Team | GPL-3.0 |
| drawings of some marks | simple-icons; gilbarbara/logos | CC0-1.0 |
| names of the emojis (`emojis.txt`) | emojibase-data, Copyright (c) 2017-2019 Miles Johnson | MIT |

The names and marks of other programs and services belong to their owners. They are there only to recognise these programs. Givre is not made,
approved or supported by them, nor by Arch Linux, CachyOS or System76.

## Text of the MIT licence
Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.

## Texts of the GPL and the MPL
`/usr/share/licenses/spdx/GPL-3.0-only.txt` and `MPL-2.0.txt`, or https://www.gnu.org/licenses/gpl-3.0.html and https://www.mozilla.org/MPL/2.0/
