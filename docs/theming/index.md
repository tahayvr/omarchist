---
outline: deep
---

# Themes

The **Themes** page (<kbd>Ctrl</kbd> + <kbd>1</kbd>) shows every theme on your system. **All themes** lists Omarchy's and yours; **Omarchist themes** lists only the ones made here. Type in the search box to find a theme by name. **Apply** switches your desktop to the theme. The <span class="icon-inline icon-inline-more" aria-hidden="true"></span> menu in the top right of each card lets you edit Omarchist themes, **Duplicate…** any theme into a new editable copy, open its folder, or delete it.

<img src="/images/themes-light.webp" alt="Themes page" class="screenshot light-only">
<img src="/images/themes-dark.webp" alt="Themes page" class="screenshot dark-only">

## Create a theme

Click **New theme** at the top right of the **Themes** page, choose **New theme** from the **Themes** menu in the title bar or the command palette, or press <kbd>Ctrl</kbd> + <kbd>N</kbd>.

<img src="/images/create-theme-light.webp" alt="New theme dialog" class="screenshot light-only">
<img src="/images/create-theme-dark.webp" alt="New theme dialog" class="screenshot dark-only">

- **Select image** builds a palette from a picture and copies the picture in as the wallpaper. The same thing from a terminal: `omarchist theme from-image <picture>`.
- **Create manually** starts from a default palette.

Either way the Theme Designer opens. Changes save as you make them; there is no Save button.

## Theme Designer

Omarchy Quattro builds your terminals, window borders, the bar, notifications, the launcher, and editor themes from one `colors.toml` file. The designer edits that file and the wallpapers. You never open a text editor: every setting is a color picker, a switch, or a choice.

<img src="/images/designer-colors-light.webp" alt="Theme Designer, Colors tab" class="screenshot light-only">
<img src="/images/designer-colors-dark.webp" alt="Theme Designer, Colors tab" class="screenshot dark-only">

Three tabs make a complete theme:

| Tab | What it sets |
| --- | --- |
| **General** | The author and **Light mode**, saved as `mode` in `colors.toml`. To rename the theme, click its name in the header, or press <kbd>Enter</kbd> on it. |
| **Colors** | The palette, the shades, the boot splash colors, and the window border colors (any Hyprland color, gradients included). |
| **Backgrounds** | Wallpapers, still or video, each with an optional intro and loop |

::: info Icons and the boot screen
Since Omarchy 4.6, icons are an icon set you pick for the whole desktop (Omarchy menu › **Appearance** › **Icons**), and the boot screen takes its colors from the theme. A theme no longer carries an icon color or a boot logo.
:::

Omarchy generates every app's look from these: terminals, the bar, notifications, btop, Neovim, VS Code, and the rest. You do not set them one by one.

::: tip Want to style single apps?
Omarchist keeps themes simple on purpose. If you want to fine-tune individual apps, try [Aether](https://github.com/bjarneo/aether), a visual theme editor made for Omarchy.
:::

The copy icon <span class="icon-inline icon-inline-copy" aria-hidden="true"></span> next to a color copies its value so you can paste it into another field. **Apply theme** (<kbd>Ctrl</kbd> + <kbd>S</kbd>), to the right of the tabs, switches your desktop to the theme you are editing; once it is the active theme the button becomes a refresh icon <span class="icon-inline icon-inline-refresh" aria-hidden="true"></span> that applies your latest changes again and keeps the wallpaper you have.

### Colors

The **Colors** tab opens with a **Live preview** of your palette (top bar pill, terminal output, selection, and generated app icons) alongside **WCAG AA/AAA contrast badges** for **Text** and **Selection**. Below it are six groups:

| Group | Colors |
| --- | --- |
| **Primary colors** | Accent, and the selection's foreground and background |
| **Normal colors** | Background, red, green, yellow, blue, magenta, cyan, and foreground: the eight terminal colors |
| **Bright colors** | Muted (the terminal's bright black), the bright versions of the six hues, and the bright foreground, which is also the cursor |
| **App icons** | Optional `icon_*` role colors (main, gradient end, mark, paper, body, edge, ink, shadow, contrast, red, orange) used by Omarchy's generated app icons |
| **Shades** | Dark, darker, and lighter background, dark and light foreground, selection, orange, and brown |
| **Boot splash** | The background, text, accent, and error colors of the boot splash, the login screen, and the shutdown screen |

Normal and bright colors stay in 8 aligned columns so each bright color sits under its normal one; the remaining groups use up to 4 columns so multi-word labels never truncate beside their copy and reset buttons. You always set the first three groups.

You can leave **App icons**, **Shades**, and **Boot splash** to Omarchy. Until you pick one, Omarchy works it out from your palette, and the value under the swatch says **auto**: the darker backgrounds are your background mixed with black, orange follows yellow, brown is a darker orange, and the boot splash uses your background, foreground, accent, and red. When you pick a color, it is yours and no longer follows the palette. The reset icon <span class="icon-inline icon-inline-rotate-ccw" aria-hidden="true"></span> next to it hands it back to Omarchy; its tooltip shows the value Omarchy uses.

Next to each **Window borders** field, a color picker sets the border's first color; the field itself still takes a full Hyprland value, such as a gradient.

::: info Themes from earlier versions
Omarchist 2.2 and earlier wrote the terminal colors as `color0` to `color15`. Omarchist still opens those themes, and the first change writes the palette in Omarchy's named colors (`red`, `muted`, `bright_foreground`, …). Your desktop looks the same before and after.
:::

### Backgrounds

**Add backgrounds** copies pictures and videos into the theme. Omarchy goes through them in name order.

- A **picture** (`png`, `jpg`, `webp`, `bmp`, or `gif`) shows as a thumbnail.
- A **video** (`mp4`, `m4v`, `mov`, `webm`, `mkv`, or `avi`) shows as a film icon with its file name.

A still picture can also have two clips, shown under its file name on its card:

| Clip | Button | When it plays |
| --- | --- | --- |
| **Intro** | Film icon | Once, when the picture becomes your background. Any video format works. |
| **Loop** | Loop icon | A video Omarchy loops for the picture. It must be an `.mp4` file, as in Omarchy's own themes. |

Click a clip's button to add one. When the picture has the clip, the button is highlighted, and clicking it removes the clip. Every card also has **↑ / ↓** reorder buttons, and still cards include **Extract palette** to rebuild the theme's colors from that wallpaper using perceptual Oklch extraction. Removing a picture removes its intro and loop too.

::: tip
Intros play only while background intros are on (`omarchy theme bg intro enable` turns them on) and Hyprland's animations are on.
:::

::: info Editing stock or community themes
Stock Omarchy themes and git-cloned community themes are read-only so updates never overwrite your changes. To customize one, open its <span class="icon-inline icon-inline-more" aria-hidden="true"></span> menu and choose **Duplicate…** to create an editable Omarchist copy.
:::

## Install a theme from git

People share Omarchy themes as git repositories (see [omarchy.org/themes](https://omarchy.org/themes/)). To install one:

1. Click **Install theme** at the top of the **Themes** page.
2. Paste the repository's `https://` address, such as `https://github.com/owner/omarchy-name-theme.git`.
3. Click **Install**, or press <kbd>Ctrl</kbd> + <kbd>Enter</kbd>.

Omarchy clones the theme into `~/.config/omarchy/themes/` and applies it. The folder is named after the repository, without `omarchy-` and `-theme`: the example above becomes `name`.

Omarchist refuses an address that would replace a theme you made: Omarchy deletes the folder of the same name before it clones. Installing the same theme again replaces the earlier copy.

**Update themes** pulls the latest version of every theme you installed from git. The button is off until you have installed one.

An installed theme is a community theme, even when its author made it with Omarchist. You cannot edit it in the Theme Designer, because the next update would undo your changes.

## Theme folder

```
~/.config/omarchy/themes/my-theme/
├── omarchist.json      # marks the theme as made by Omarchist; do not edit
├── colors.toml         # the palette Omarchy generates everything from
└── backgrounds/        # wallpapers: pictures and videos
    ├── intros/         # a picture's intro, named after it (dusk.png → dusk.mp4)
    └── loops/          # a picture's loop, named after it (dusk.png → dusk.mp4)
```

Omarchy generates everything else when you apply the theme. If a theme folder also holds an app's own file, such as `btop.theme` or `alacritty.toml`, Omarchy uses that file instead of generating one. Omarchist never writes these files. Delete one to let Omarchy generate it again.
