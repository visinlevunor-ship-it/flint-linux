# Make it yours: `pkg config`

Colors, gradients, wallpaper, gaps: everything goes through one command. It changes only *your*
settings, so it needs no root, and running programs change at once.

```sh
pkg config dwm                                  # what can be changed, and how it is now
pkg config dwm install theme ocean              # colors and wallpaper together
pkg config dwm set color ff5577                 # one color
pkg config dwm set color 1a1a2e e94560 45       # a gradient: from, to, angle
pkg config dwm set wallpaper ~/cat.png          # a picture
pkg config dwm set wallpaper black to gold      # or a color or gradient
pkg config dwm set gaps 10
```

Instead of `dwm`, write any program that has settings (`pkg config st ...`), or `all`:

```sh
pkg config all install theme forest             # every program, so that they match
```

## Undo

```sh
pkg config dwm reset gaps                       # one setting back to the default
pkg config dwm reset                            # all of them (a copy stays in ~/.config/flint/dwm.old)
pkg config dwm delete                           # delete your settings and the copy
```

`delete` asks twice, and only a typed `Y` counts, both times. The program itself always stays
installed, with its default look.

## Themes

`flint` (gold on black, the default), `light`, `mono`, `ocean`, `forest` and `sunset`. The last three
have gradients.

Your own theme is a small text file, `~/.config/flint/themes/NAME`:

```
color #ff9e00 #ff006e 45
background #1a0b1e
text #ffe8dc
border #3c1a3d
wallpaper #240046 #9d4edd #ff6d00 75
```

Then: `pkg config all install theme NAME`. To share it, give people the file.

## How to write a color

| You write | You get |
|---|---|
| `ff5577` or `"#ff5577"` | that color |
| `f57` | the short form of the same |
| `gold`, `red`, `blue`, `teal`, `pink`, ... | a named color |
| `ff9e00 ff006e` | a gradient, at 45 degrees |
| `ff9e00 ff006e 90` | a gradient at 90 degrees |
| `240046 9d4edd ff6d00 75` | a gradient through three colors (up to eight) |
| `"#ff9e00 -> #ff006e 90"` | the same with an arrow |

**Put quotes around it when you use `#` or `->`.** Without them the shell takes everything after a
`#` for a comment, and `>` for the name of a file to write. Leaving the `#` out is easier.

## Typed something wrong?

`pkg` asks what you meant, and Enter runs it:

```
$ pkg dwm config set gaps 10
pkg: unknown command 'dwm'
Did you mean: pkg config dwm set gaps 10  [Y/n]
```

That works for words in the wrong order, typos in commands, programs, settings, themes and package
names, and for habits from other systems (`pkg add ripgrep`). Where something would be removed,
Enter means no. In a script nobody is there to ask, so `pkg` prints the suggestion and stops.

## For everybody on the computer

`flint-install` asks for a desktop, a look and a theme. What you pick there is in
`/etc/flint/settings/` and counts for everybody who has not chosen anything with `pkg config`. dwm
starts by itself when you log in on the first screen, because `/etc/flint/desktop` names it: delete
that file to stay in the terminal, and type `startx` when you want dwm.

## Which look dwm itself has

Settings change one build of a program. dwm and st also come in whole different configurations, as
packages:

```sh
pkg config                                      # all of them (* = installed)
pkg config install dwm-1                        # Flint's own dwm, the one with settings
```

## For people who make packages

A program gets settings through a file in its package, `/usr/share/flint/settings/PROGRAM`:

```
# set KEY KIND DEFAULT ABOUT
set color gradient #ffc94a What is in focus
set wallpaper picture "#0b0b0c #3a3d44 90" Behind the windows
set gaps number:0:200 10 Space between windows
set bar choice:top,bottom,off top Where the bar is
```

The kinds are `color`, `gradient` (a color, too), `picture` (a color or gradient, too),
`number:LEAST:MOST`, `choice:A,B,C` and `text`. Use the names `color`, `background`, `text`, `border`
and `wallpaper` where they fit, because themes set those.

`pkg` writes what somebody chose to `~/.config/flint/PROGRAM`, as `KEY VALUE` lines with colors as
`#rrggbb` and gradients as `#rrggbb #rrggbb ANGLE`. A program can read that file itself; when it changes,
`pkg` sends the program SIGURG, which programs that don't expect it ignore. For a program with a
format of its own, the settings file also says what to write where:

```
file .config/hypr/flint.conf
| general {
|     gaps_in = {gaps}
|     col.active_border = {color:hypr}
| }
```

`{KEY}` is the value, `{KEY:first}` a gradient's first color, `{KEY:hex}` that without the `#`, and
`{KEY:hypr}` the way Hyprland writes colors and gradients.
