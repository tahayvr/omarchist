---
outline: deep
---

# Software

The **Software** page (<kbd>Ctrl</kbd> + <kbd>5</kbd>) is a small app store for what Omarchy's **Install** and **Remove** menus offer: browsers, editors, terminals, AI apps and coding agents, command-line tools, services, development languages, games, plus native **Web apps** and **TUI apps** management. You see what is on your machine, what each app is, and install or remove it with one button.

<img src="/images/software-light.webp" alt="Software page" class="screenshot light-only">
<img src="/images/software-dark.webp" alt="Software page" class="screenshot dark-only">

The page reads Omarchy's own menu every time you open it, so it always offers exactly what your Omarchy version offers. After the menu's entries come [more apps](#more-apps) from Omarchy's package repository.

## Find something

- The list on the left holds **All**, **Installed**, **Web apps**, **TUI apps**, and one entry per category: **Browsers**, **Editors**, **Terminals**, **AI desktop apps**, **AI coding CLIs**, **CLI tools**, **Services**, **Development**, **Gaming**, **Dictation**, and **More apps**. Each shows how many entries it holds. The **Web apps** and **TUI apps** views include native creation and removal dialogs that write standard desktop launcher entries.
- **All** and **Installed** show every category, each under its own heading. A category shows only its own software.
- Type in the search box to filter. Names, descriptions, and category names all match, so `password` finds the password managers and `browser` shows every browser. The counts on the left follow the search, so you see where the matches are.
- Above the grid you see how many entries the choice holds and how many of them are installed.

Each tile shows the app's icon (before it is installed, the one from Omarchy's menu or the app's own project, or else its initial), its name, a line about what it is, and **Installed** when it is on your machine. Entries your machine cannot run (for example an x86-only app on an ARM machine) and removals with nothing to remove are hidden, as they are in the menu.

## Install or remove

A tile has the button that fits its state:

| Button | What happens |
| --- | --- |
| **Install** | Omarchy's installer runs exactly as the menu runs it: in a floating terminal or, on newer versions of Omarchy, behind a notification that shows its progress. |
| **Remove** | Omarchist asks first. Then Omarchy's remover runs the same way. |

Some installed apps have no **Remove**, because Omarchy's menu has no remover for them (most editors). While it runs, the button says **Installing…** or **Removing…**. When it ends or you close the terminal, Omarchist checks the entry again and tells you how it ended:

- **Installed 'Chrome'** or **Removed 'Chrome'** when the state changed.
- **'Chrome' is still not installed** or **'Chrome' is still installed** when it did not, for example because you closed the terminal early.

A few entries install something you pick rather than one app, such as **Docker DB** and **Game Vibes**. Omarchy cannot tell whether they are "installed", so they show no state. When they end, Omarchist only says that they finished.

## More apps

Omarchy packages many apps that its menu does not mention, such as Helium, Omareel, and Typora. **More apps** lists them. They install and remove as packages in Omarchy's floating terminal, and update with the rest of your system.

Only apps that your machine can install are listed: Omarchist looks them up in the package database that Omarchy already keeps on your machine, so the list fits your release channel and processor. An app that Omarchy adds to its menu later moves to the menu's category.

## Install anything else

The toolbar holds Omarchy's general installers:

- **Install a package…** opens Omarchy's package picker.
- The <span class="icon-inline icon-inline-more"></span> menu next to it holds **Install from the AUR…**, **Install a web app…**, **Install a TUI app…**, and **Remove a package…**.

Each runs in Omarchy's floating terminal. When it closes, Omarchist checks every entry again, so an app you installed this way shows up as installed.

::: tip
Omarchist reads the state again when you come back to the window, so software you install from a terminal or from Omarchy's menu shows up too. Press <kbd>Ctrl</kbd> + <kbd>R</kbd> to read the menu and the state again at once.
:::

## Use the keyboard

| Keys | Action |
| --- | --- |
| <kbd>Ctrl</kbd> + <kbd>F</kbd>, or <kbd>/</kbd> from the lists | Search |
| <kbd>↓</kbd> from the search box | Go to the grid |
| <kbd>Escape</kbd> in the search box | Clear the search, then go to the grid |
| <kbd>↑</kbd> / <kbd>↓</kbd>, <kbd>Home</kbd>, <kbd>End</kbd> in the category list | Choose a category |
| <kbd>Enter</kbd> or <kbd>→</kbd> in the category list | Go to the grid |
| Arrows, <kbd>Home</kbd>, <kbd>End</kbd> in the grid | Move between tiles |
| <kbd>Enter</kbd> in the grid | Install the selected entry, or remove it when it is installed |

The category list and the grid are one stop each for <kbd>Tab</kbd>.

## Your own menu entries

Omarchy lets you add entries to its menu in `~/.config/omarchy/extensions/omarchy-menu.jsonc`. The Software page reads that file too. Add an entry under `install.` or `remove.`, with an `action`, and it shows up on the page. For example:

```jsonc
{
  "install.mine": {"label": "Mine"},
  "install.mine.htop": {
    "label": "htop",
    "disabled": "omarchy-pkg-present htop",
    "action": "omarchy-launch-floating-terminal-with-presentation 'omarchy-pkg-add htop'"
  },
  "remove.mine.htop": {
    "label": "htop",
    "when": "omarchy-pkg-present htop",
    "action": "omarchy-launch-floating-terminal-with-presentation 'omarchy-pkg-drop htop'"
  }
}
```

- `disabled` on an install entry says the software is already installed.
- `when` on a remove entry says there is something to remove.
- `when` on an install entry hides it when the condition fails.

An install entry and a remove entry with the same path (`mine.htop`) are one tile on the page. A submenu the page does not know (`install.mine`) becomes a category named by its label. If the file cannot be read, the page says so above the list and shows Omarchy's own entries.

## When the page cannot work

If Omarchy's menu file (`/usr/share/omarchy/default/omarchy/omarchy-menu.jsonc`) is missing or cannot be read, the page says why and offers **Try again**.

## How it works

The page reads the `install.*` and `remove.*` entries of Omarchy's menu, merges your extensions over them, and pairs each install entry with the remove entry at the same path. It checks each entry's conditions with `bash`, a few at a time, in the background. They are the same checks the menu runs, such as `omarchy-pkg-present` and `omarchy-hw-x86`. Install and Remove run the entry's `action` with `bash -lc`, the way the menu does. Omarchist then waits for Omarchy's floating terminal to close, or for its background install or removal to end, before it checks again.

The page lists software only. It leaves out what the menu offers that is not one app:

- **Style** (themes, backgrounds, icons, fonts), **Theme**, and **Icons**: the [Themes](/theming/) page and **Configuration** > **Fonts** handle these.
- **Security** (fingerprint, FIDO2, SSH server, sudoless Docker): setup of your machine, not apps.
- **Preinstalls** and **Factory Reset**.
- **Package**, **AUR**, **Web App**, **TUI**, and **Windows**: they install whatever you name. The general ones are in the toolbar instead.
