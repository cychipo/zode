---
title: Browser
description: Open web pages in a tab beside your code, with developer tools, device sizes, and links from the terminal and editor opening there.
---

# Browser

Zode has a browser that opens as an editor tab. The globe icon in the left rail, just above the database icon, opens it (`browser: toggle browser` in the command palette). Press the icon again to go back to the tab you were reading.

It uses the web engine your system already has: WebKit on macOS and Microsoft Edge WebView2 on Windows. Nothing is downloaded, and nothing runs until a browser tab is shown.

## Platforms

| Platform | Engine                | Developer tools        |
| -------- | --------------------- | ---------------------- |
| macOS    | WebKit (as in Safari) | Safari's Web Inspector |
| Windows  | WebView2 (Chromium)   | Edge DevTools          |
| Linux    | Not yet available     | —                      |

On Linux, and on a Windows machine without the WebView2 runtime, links open in your default browser, and a browser tab offers **Open in Default Browser**.

Browser extensions (such as React DevTools) and Lighthouse are not available. Use **Open in Default Browser** in the toolbar when you need them.

## Opening links

Links in the terminal, in code, in hover popups, in Markdown previews and in agent replies open in the Zode browser when you hold `cmd` (macOS) or `ctrl` (Linux, Windows) and click them. Right-click a link to choose:

- **Open in IDE Browser**
- **Open in Default Browser**
- **Copy Link**

Only `http` and `https` links open inside Zode. Signing in to Zode, GitHub and other services always uses your default browser, because those pages need its saved logins.

To open links in your default browser instead, set:

```json
{
  "browser": {
    "open_links_in": "system"
  }
}
```

### Links from remote projects

In a project opened over SSH, a link to `localhost` points at the remote machine. When you open one, Zode forwards that port over the project's SSH connection and opens the forwarded address, for example `http://localhost:3000` becomes `http://127.0.0.1:3000` on your computer. The forward lasts until the project disconnects. If the server does not allow port forwarding, Zode shows the error with an **Open original URL** button and opens nothing by itself. Docker and other non-SSH connections open the link as written.

To open `localhost` links as written, without forwarding, turn it off:

```json
{
  "browser": {
    "forward_remote_localhost": false
  }
}
```

## The toolbar

Back, forward, reload (stop while loading), the address bar, the preview size, developer tools and **Open in Default Browser**. Text in the address bar that is not an address is searched for, with the address in `browser.search_url` (`%s` stands for the text); an empty or relative value falls back to DuckDuckGo. `localhost` and IP addresses open over `http`, other addresses over `https`.

| Action                | macOS                                 | Linux, Windows               |
| --------------------- | ------------------------------------- | ---------------------------- |
| Focus the address bar | `cmd-l`                               | `ctrl-l`                     |
| Reload                | `cmd-r`                               | `ctrl-r`, `f5`               |
| Back / forward        | `cmd-[` / `cmd-]`                     | `alt-left` / `alt-right`     |
| Developer tools       | `cmd-alt-i`                           | `ctrl-shift-i`, `f12`        |
| Find in page          | `cmd-f`, then `enter` / `shift-enter` | `ctrl-f`, `f3` / `shift-f3`  |
| Zoom                  | `cmd-=`, `cmd--`, `cmd-0`             | `ctrl-=`, `ctrl--`, `ctrl-0` |
| New browser tab       | `cmd-t`                               | `ctrl-t`                     |

Printing and clearing browsing data are in the command palette (`browser: print`, `browser: clear browsing data`).

**Open in a Floating Window** in the toolbar opens the page in a window of its own that stays above other windows, with its own page; the tab stays where it was. Links that ask for a new window open in that window's page. The browser is also on the `+` menu of the floating dock.

Developer tools always open in a window of their own, including from **Inspect Element** in the page's right-click menu. The pin button next to developer tools keeps their window above Zode's, so it stays in view while you click around the page. It applies to every browser tab and lasts until Zode quits. Tools opened from the floating window always sit above it, pinned or not.

A page can only ask for new windows with web addresses (`http`, `https`, or a blank page); requests for `file:`, `javascript:` and other addresses are ignored. The address bar and the saved tab address always come from the browser itself, never from the page.

## Device sizes

The size menu in the toolbar shows the page at a phone, tablet or laptop size, centered in the tab. Phone and iPad sizes also send a mobile user agent, so sites that check it serve their mobile pages; switching to or from one reloads the page. The rotate button turns the device.

## Cookies, downloads and permissions

Cookies and site data are shared by every browser tab in every project, and kept when you quit. **Clear browsing data** deletes them all.

Downloads go to your Downloads folder (made if it is missing), never over an existing file. Names a file system would refuse, such as `CON`, trailing dots or `?`, are changed. A bar under the page shows progress and **Show in Folder**.

When a page asks for the camera or microphone, the system asks you first.

## Memory

A browser tab costs nothing until it is shown. A tab you have not looked at for 10 minutes releases its page and reloads it when you come back; a tab that is still downloading keeps its page until the download ends. Change the time, or turn it off with `0`:

```json
{
  "browser": {
    "unload_hidden_tabs_after_minutes": 10
  }
}
```

Browser tabs are restored when you reopen a project, as addresses only; each page loads when you first show its tab.
