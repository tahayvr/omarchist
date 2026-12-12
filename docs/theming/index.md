---
outline: deep
---

# Themes

The **Themes** page (<kbd>Ctrl</kbd> + <kbd>1</kbd>) shows every theme on your system. **All themes** lists Omarchy's and yours; **Omarchist themes** lists only the ones made here. Type in the search box to find a theme by name. **Apply** switches your desktop to the theme. The <span class="icon-inline icon-inline-more" aria-hidden="true"></span> menu edits it, opens its folder, or deletes it.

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
| **Colors** | Accent, background, foreground, selection, and the 16 ANSI colors, plus the window border colors (any Hyprland color, gradients included). Everything else is generated from these. |
| **Backgrounds** | Wallpapers, shown as cards with a remove button and copied into the theme folder |

::: info Icons and the boot screen
Since Omarchy 4.6, icons are an icon set you pick for the whole desktop (Omarchy menu › **Appearance** › **Icons**), and the boot screen takes its colors from the theme. A theme no longer carries an icon color or a boot logo.
:::

Omarchy generates every app's look from these: terminals, the bar, notifications, btop, Neovim, VS Code, and the rest. You do not set them one by one.

::: tip Want to style single apps?
Omarchist keeps themes simple on purpose. If you want to fine-tune individual apps, try [Aether](https://github.com/bjarneo/aether), a visual theme editor made for Omarchy.
:::

The copy icon <span class="icon-inline icon-inline-copy" aria-hidden="true"></span> next to a color copies its value so you can paste it into another field. **Apply theme** (<kbd>Ctrl</kbd> + <kbd>S</kbd>), to the right of the tabs, switches your desktop to the theme you are editing; once it is the active theme the button becomes a refresh icon <span class="icon-inline icon-inline-refresh" aria-hidden="true"></span> that applies your latest changes again and keeps the wallpaper you have. Next to each **Window Borders** field, a color picker sets the border's first color; the field itself still takes a full Hyprland value, such as a gradient.

::: warning
Omarchist edits only the themes it created. Omarchy's own themes and themes you installed from elsewhere are listed, but you cannot open them in the Theme Designer. Create your own theme instead.
:::

## Theme folder

```
~/.config/omarchy/themes/my-theme/
├── omarchist.json      # marks the theme as made by Omarchist; do not edit
├── colors.toml         # the palette Omarchy generates everything from
└── backgrounds/        # wallpapers
```

Omarchy generates everything else when you apply the theme. If a theme folder also holds an app's own file, such as `btop.theme` or `alacritty.toml`, Omarchy uses that file instead of generating one. Omarchist never writes these files. Delete one to let Omarchy generate it again.
