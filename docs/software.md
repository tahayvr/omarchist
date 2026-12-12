---
outline: deep
---

# Software

The **Software** page (<kbd>Ctrl</kbd> + <kbd>5</kbd>) lists everything Omarchy's **Install** and **Remove** menus offer: browsers, editors, AI tools, development languages, services, games, fonts, and more. You see what is on your machine and install or remove it with one button.

The page reads Omarchy's own menu every time you open it, so it always offers exactly what your Omarchy version offers. Nothing is kept in a list of Omarchist's own.

## Find something

- The page groups entries the way the menu does, for example **Browser**, **Editor**, **AI · CLI**, and **Development · JavaScript**. Entries that sit right under Install or Remove, such as **Package**, **Web App**, and **Windows**, are under **Other**.
- Type in the search box to filter every group at once. A group's name matches too, so `browser` shows every browser.
- Use the filter to show **All**, only what is **Installed**, or only what is **Not installed**. The filter shows how many entries each one holds.

Each entry shows its icon from the menu, its name, and whether it is installed. Entries your machine cannot run (for example an x86-only app on an ARM machine) and removals with nothing to remove are hidden, as they are in the menu.

## Install or remove

Every entry has one button:

| Button | What happens |
| --- | --- |
| **Install** | Omarchy's installer runs in its floating terminal, exactly as the menu runs it. |
| **Remove** | Omarchist asks first. Then Omarchy's remover runs in its floating terminal. |

While the terminal is open, the entry says **Running in the terminal…**. When you close the terminal, Omarchist checks the entry again and tells you how it ended:

- **Installed 'Chrome'** or **Removed 'Chrome'** when the state changed.
- **'Chrome' is still not installed** or **'Chrome' is still installed** when it did not, for example because you closed the terminal early.

Some entries are tools rather than one program: **Package** and **AUR** open a package picker, and **Web App** and **TUI** create a launcher. Omarchy cannot tell whether they are "installed", so these entries show both buttons and no state. When their terminal closes, Omarchist only says that it closed.

::: tip
Omarchist reads the state again when you come back to the window, so software you install from a terminal or from Omarchy's menu shows up too. Press <kbd>Ctrl</kbd> + <kbd>R</kbd> to read the menu and the state again at once.
:::

## Use the keyboard

| Keys | Action |
| --- | --- |
| <kbd>Ctrl</kbd> + <kbd>F</kbd>, or <kbd>/</kbd> from the list | Search |
| <kbd>↓</kbd> from the search box | Go to the list |
| <kbd>Escape</kbd> in the search box | Clear the search, then go to the list |
| <kbd>Alt</kbd> + <kbd>1</kbd> … <kbd>3</kbd> | Show all, what is installed, or what is not |
| Arrows, <kbd>Home</kbd>, <kbd>End</kbd> | Move between entries |
| <kbd>Enter</kbd> | Install the selected entry, or remove it when it is installed |

The filter is one stop for <kbd>Tab</kbd>; <kbd>←</kbd> / <kbd>→</kbd> change it.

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

An install entry and a remove entry with the same path (`mine.htop`) are one row on the page. If the file cannot be read, the page says so above the list and shows Omarchy's own entries.

## When the page cannot work

If Omarchy's menu file (`/usr/share/omarchy/default/omarchy/omarchy-menu.jsonc`) is missing or cannot be read, the page says why and offers **Try again**.

## How it works

The page reads the `install.*` and `remove.*` entries of Omarchy's menu, merges your extensions over them, and pairs each install entry with the remove entry at the same path. It checks each entry's conditions with `bash`, a few at a time, in the background. They are the same checks the menu runs, such as `omarchy-pkg-present` and `omarchy-hw-x86`. Install and Remove run the entry's `action` with `bash -lc`, the way the menu does. Omarchist then waits for Omarchy's floating terminal to close before it checks again.

Omarchy's **Factory Reset** is in the Remove menu but is not software, so the page leaves it out.
