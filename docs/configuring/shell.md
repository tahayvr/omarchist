---
outline: deep
---

# Bar, Dock, and Plugins

Omarchy's desktop shell draws the bar, the dock, and every panel and overlay. Three pages of **Configuration** (<kbd>Ctrl</kbd> + <kbd>2</kbd>) set them up: **Bar**, **Dock**, and **Plugins**. They sit with Omarchy's other settings, below the Hyprland pages.

Every change goes through Omarchy's own commands (`omarchy bar`, `omarchy dock`, `omarchy plugin`), so it is the same change you make from a terminal or Omarchy's menu. The pages show it at once and then read `~/.config/omarchy/shell.json` back. A change you make elsewhere, such as a right click on the clock, shows up on the page while it is open.

## Bar

The first rows set the bar itself:

| Setting | What it does |
| --- | --- |
| **Show Bar** | Hides the bar for a clean screen. |
| **Position** | The edge of the screen the bar sits on. |
| **Background** | Solid, glass (what is behind the bar, blurred), or none. |

### Widgets

Below, **Widgets** shows the bar's six sections with their widgets in order:

| Section | Where it is |
| --- | --- |
| **Left** | The left end of the bar. |
| **Before the center** | Hangs off the left edge of the center box. |
| **Center** | The box in the middle; its widgets are centered as one group. |
| **After the center** | Hangs off the right edge of the center box. |
| **Right** | The right end of the bar. |
| **Tray drawer** | Inside the tray widget's drawer. |

On a vertical bar, left is the top and right is the bottom.

- **Add a widget**: click **Add** next to a section and pick a widget. It goes at the end of that section. The menu lists the widgets that are not on the bar yet, and those that can appear more than once, such as **Spacer** and **Indicators**.
- **Move a widget**: select it and click its up or down arrow. Past the first or last widget of a section, it moves into the section before or after.
- **Remove a widget**: select it and click its trash button. A widget with settings of its own, such as a world clock's cities, asks first, because its settings leave with it.

### Widget settings

Select a widget to see its settings below the sections. Each widget describes its settings in its manifest, so a plugin you add brings its own. A few examples:

| Widget | Settings |
| --- | --- |
| **Clock** | The format the bar shows, the other format a right click switches to, and the first day of the calendar's week. |
| **Weather** | Celsius, Fahrenheit, or from your region, and how often it refreshes. |
| **Spacer** | Its size in pixels. |
| **Indicators** | Which indicators it shows (all when none are chosen), and whether inactive ones show without a hover. |

A text or number setting applies when you press <kbd>Enter</kbd> or leave the field. A switch or a choice applies at once.

### From the keyboard

Each section is one stop for <kbd>Tab</kbd>.

| Keys | What they do |
| --- | --- |
| <kbd>↑</kbd> <kbd>↓</kbd>, <kbd>Home</kbd> <kbd>End</kbd> | Select a widget in the section. |
| <kbd>Alt</kbd> + <kbd>↑</kbd> <kbd>↓</kbd> | Move the widget, into the next section at either end. |
| <kbd>Delete</kbd> | Take the widget off the bar. |
| <kbd>Enter</kbd> | Go to the widget's settings. |

The same command from a terminal:

```bash
omarchy bar move omarchy.weather --section left --index 0
omarchy bar set omarchy.clock format "HH:mm"
```

## Dock

| Setting | What it does |
| --- | --- |
| **Show Dock** | Always; until the workspace has a window; only while the pointer is at the screen's edge; or never. |
| **Position** | The edge of the screen the dock sits on. |
| **Background** | A glassy shelf under the icons once the workspace has a window, always, or never. |

**Pinned apps** lists the apps the dock keeps, in order. Click **Pin an app…** and pick one of your installed apps to add it at the end. Select an app to move it with its up and down arrows, or to unpin it with its trash button. From the keyboard, <kbd>Alt</kbd> + <kbd>↑</kbd> <kbd>↓</kbd> moves the app and <kbd>Delete</kbd> unpins it.

Until you pin or unpin something, the dock shows Omarchy's default apps. Your first change starts from that list.

## Plugins

**Plugins** lists every plugin the shell knows: Omarchy's own widgets, panels, overlays, and services, and the plugins you added. Each row shows the plugin's kinds and its id.

- **Turn a plugin on or off** with its switch, or <kbd>Space</kbd>. For a bar widget, on means it is on the bar; turning it on puts it in its usual section. A built-in plugin that you turn off stays off until you turn it on again.
- **Update** <span class="icon-inline icon-inline-refresh"></span> pulls a plugin you added from git (<kbd>Ctrl</kbd> + <kbd>U</kbd>). It opens Omarchy's terminal, which shows the changes and asks before it applies them.
- **Remove** (the trash button) deletes a plugin you added, after asking (<kbd>Delete</kbd>). A plugin that is not a git checkout is kept as a backup in `~/.config/omarchy/plugins`.

The Omarchist widget has no Remove button. To take it off the bar, switch it off here or use **Show Omarchist in the Bar** in [Settings](./bar-widget).

### Add a plugin from git

1. Click **Add from git…**.
2. Paste the plugin's `https://` URL, for example `https://github.com/you/omarchy-weather.git`.
3. Click **Add…**. Omarchy's terminal opens, warns you that plugins run unsandboxed, clones and checks the plugin, and asks whether to turn it on and where to put a widget.

Only add plugins from people you trust, and read their code first. The page reads the list again when the terminal closes.

## How it works

The pages read `~/.config/omarchy/shell.json`, or Omarchy's defaults when you have none, and the plugin manifests that `omarchy-plugin-catalog` finds in Omarchy's folder and in `~/.config/omarchy/plugins`. Changes run in the background, one after another:

| Change | Command |
| --- | --- |
| Move a widget | `omarchy bar move <id> --from-section … --from-index … --section … --index …` |
| Add a widget | `omarchy plugin enable <id> --section … --index …` |
| Remove a widget | `omarchy plugin disable <id>` |
| Change a widget's setting | `omarchy bar set <id> <key> <value> --section … --index …` |
| Pin, unpin, reorder | `omarchy dock pin`, `unpin`, `pinned <ids…>` |
| Turn a plugin on or off | `omarchy plugin enable` or `disable` |
| Update, remove, add | `omarchy plugin update`, `remove --yes`, `add <url>` |

Two cases need more than one command:

- **A second copy of a widget.** `omarchy plugin enable` moves a widget that is already on the bar instead of adding another, so Omarchist writes the extra copy into `shell.json` and asks the shell to reload it, the way Omarchy's own scripts commit a change.
- **Removing a later copy.** `omarchy plugin disable` removes the first copy the shell finds, so Omarchist first moves the copy you chose to the front of the bar.

If a command fails, a notification says why, and the page reads `shell.json` back to show what the shell has.
