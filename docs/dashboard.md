# Dashboard

The Dashboard is the page Omarchist opens on (<kbd>Ctrl</kbd> + <kbd>0</kbd>). It shows what your desktop is set to right now, puts the switches you flip most within reach, and tells you when something needs you.

The cards arrange themselves in one, two, or three columns as the window gets wider. Each card's heading has a link to the page it belongs to.

## Cards

| Card | What it shows | What you can do |
| --- | --- | --- |
| **Needs attention** | Things that are wrong or waiting. It appears only when there is something to show. | Each line has one button that opens the place where you fix it. |
| **Look** | The wallpaper, theme, palette, icon set, and font in use. | **Next background** switches to the theme's next wallpaper. **Edit theme** opens the Theme Designer when the theme is one you made in Omarchist. |
| **Quick settings** | Night light, do not disturb, stay awake, Bluetooth, the bar, and the bar's background. | Flip a switch or pick a value. These are the same settings as on the [Configuration](/configuring/omarchy) page. |
| **System** | Omarchy's version and channel, Hyprland, the kernel, battery, Wi-Fi, displays, memory, disk, and uptime. | Read-only. |
| **Keybinds** | How many binds are in effect, how many you changed, and your latest changes. | Open [Keybinds](/configuring/keybinds) from the heading. |
| **Flows** | Pinned flows, the latest runs, and the automations that are on. | Run a pinned flow, run a flow again, open a run's history, and turn automations on or off. |

The cards read their values again every few seconds while the Dashboard is on screen. A change you make from the bar, a keybind, or Omarchy's menu shows up without a restart.

## Needs attention

A healthy system shows no **Needs attention** card. It appears for:

- An Omarchy update that is available.
- Errors in your Hyprland config.
- A `hyprland.lua` that no longer loads Omarchist's settings and keybinds.
- Saved settings or keybinds that Omarchist cannot read.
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

## Choose your cards

1. Open **Settings** (<kbd>Ctrl</kbd> + <kbd>,</kbd>).
2. Pick **Dashboard**.
3. Switch off the cards you do not want.

**Needs attention** has no switch: it shows only when something needs you.
