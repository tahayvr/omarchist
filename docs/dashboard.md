# Dashboard

The Dashboard is the page Omarchist opens on (<kbd>Ctrl</kbd> + <kbd>0</kbd>). It shows what your desktop is set to right now, puts the switches you flip most within reach, and tells you when something needs you.

<img src="/images/dashboard-light.webp" alt="Dashboard page" class="screenshot light-only">
<img src="/images/dashboard-dark.webp" alt="Dashboard page" class="screenshot dark-only">

The cards sit in rows on a grid of one, two, or three columns, depending on how wide the window is (capped at 1400 px so ultrawide screens stay comfortable). Look and Flows take two columns, System takes a whole row, and the cards of a row always end on the same line. In the header, **Search…** (<kbd>Ctrl</kbd> + <kbd>K</kbd>) opens the Omnibox command palette and **Customize** opens the Dashboard page of Settings, where you choose and order the cards.

## Cards

| Card | What it shows | What you can do |
| --- | --- | --- |
| **Needs attention** | Things that are wrong or waiting. It appears only when there is something to show, and adds a count badge next to Dashboard in the sidebar. | Each line opens the place where you fix it. |
| **Look** | The wallpaper, theme, mode (light or dark), clickable color swatches, icon set, and font in use. A video wallpaper shows its name. | Click any swatch to copy its hex value. **Change theme** picks another theme. **Next background** switches to the theme's next wallpaper. **Edit theme** opens Omarchist themes in the Theme Designer; **Duplicate…** clones stock or community themes so you can edit your own copy. |
| **Quick settings** | The settings you chose, such as night light, do not disturb, stay awake, Bluetooth, the bar, and the power profile (switches and Omarchy dropdowns). | Flip a switch or pick a value. These are the same settings as on the [Configuration](/configuring/omarchy) page. |
| **System** | Circular gauges for **Memory**, **Disk**, and **Battery**, live **CPU trend** and **Memory trend** sparklines, and a uniform grid of specs: Omarchy's version and channel, Hyprland, the kernel, Wi-Fi, displays, uptime, Hyprland overrides, and installed apps. | The Omarchy figure opens the Omarchy dialog. Battery (gauge), Wi-Fi, displays, and overrides open Configuration; apps opens Software. |
| **Keybinds** | How many binds are in effect, how many you changed, any keybind conflicts, and your latest changes rendered as keycaps. | A conflict warning or change opens [Keybinds](/configuring/keybinds). **Add keybind** opens the dialog that adds one. |
| **Flows** | Pinned flows, the latest runs (with a progress bar when a flow is running), and the automations that are on. | Run a pinned flow, run a flow again, open a run's history, and turn automations on or off. |

The cards read their values again every few seconds while the Dashboard is on screen. A change you make from the bar, a keybind, or Omarchy's menu shows up without a restart.

## Change your theme

1. Press **Change theme** on the **Look** card.
2. Type to search, or use the arrow keys to move through the themes. The theme you use now is marked **Current**.
3. Press <kbd>Enter</kbd> or click a theme to apply it.

Press <kbd>Escape</kbd> to close the dialog without changing anything.

## Needs attention

A healthy system shows no **Needs attention** card. It appears for:

- An Omarchy update that is available. Omarchist checks on the schedule you set in **Settings** > **Omarchy**.
- Errors in your Hyprland config.
- A `hyprland.lua` that no longer loads Omarchist's settings and keybinds.
- Saved settings or keybinds that Omarchist cannot read.
- Keybind conflicts (chords bound more than once).
- Keybind changes that no longer match a bind Omarchy ships, usually after an Omarchy update moved or renamed it.
- Flow files that cannot be read, and flows that run a program you have not installed.
- A [catalog](/flows/catalog) flow with a newer version, or one that was pulled.
- Automations that are on while the automations service is off.

## Pin a flow

Pin the flows you run most, and they become run buttons at the top of the **Flows** card.

1. Open **Flows**.
2. Open a flow card's menu <span class="icon-inline icon-inline-more" aria-hidden="true"></span>.
3. Choose **Pin to Dashboard**.

To remove it, choose **Unpin from Dashboard** from the same menu.

## Choose and order your cards

1. Open **Settings** (<kbd>Ctrl</kbd> + <kbd>,</kbd>).
2. Pick **Dashboard**.
3. Under **Cards**, use the arrow buttons to move a card up or down the page, and switch off the cards you do not want.

**Needs attention** has no switch and always comes first: it shows only when something needs you.

## Choose your quick settings

1. Open **Settings** (<kbd>Ctrl</kbd> + <kbd>,</kbd>).
2. Pick **Dashboard**.
3. Under **Quick settings**, switch on the settings you want on the card.

The list holds every Omarchy switch and choice from the Configuration page. The card shows them in the order you switched them on. A setting your machine does not have, such as the battery profile on a desktop, stays off the card.

## Use the keyboard

| Key | What it does |
| --- | --- |
| <kbd>Tab</kbd> | Moves to the next control. Each list on a card is one stop. |
| <kbd>↑</kbd> <kbd>↓</kbd> | Moves through the rows of a list. <kbd>←</kbd> <kbd>→</kbd> move through the pinned flows. |
| <kbd>Enter</kbd> | Opens the highlighted row: the place it belongs to, a flow's editor, or a run's history. On a pinned flow, it runs the flow. |
| <kbd>Shift</kbd> + <kbd>Enter</kbd> | Runs a past flow again, or stops a running one. |
| <kbd>Escape</kbd> | Moves between the sidebar and the page. |

A card scrolls into view when it takes focus.
