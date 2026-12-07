---
title: Run on Another Machine - Zode
description: Keep your code on this machine and run its builds, tests, terminals, language servers and dev servers on another Zode of your account.
---

# Run on another machine

Your project stays on this machine (call it **A**): you edit it here, and its
git, agents and unsaved changes never leave. Another Zode of your account
(**B**) runs the things you choose: tasks, terminals, language servers and the
servers your app starts. Zode keeps a copy of the project's files on B for
them to work on.

This is the reverse of [remote development](./remote-development.md), where
the code lives on the other machine. Use it when B is faster, runs another
operating system (build for Windows from a Mac), or has the hardware or
network a build needs.

- [Before you start](#before-you-start)
- [Run a task on B](#run-a-task-on-b)
- [Open a terminal on B](#open-a-terminal-on-b)
- [Run a language server on B](#run-a-language-server-on-b)
- [Open a dev server running on B](#open-a-dev-server-running-on-b)
- [Debug a program running on B](#debug-a-program-running-on-b)
- [What is copied](#what-is-copied)
- [Status and errors](#status-and-errors)
- [Measure the connection](#measure-the-connection)
- [What pairing allows](#what-pairing-allows)
- [Limits](#limits)

## Before you start

1. Sign in to the same Zode account on both machines.
2. On B, turn on [Remote control](./remote-control.md#turn-it-on).
3. On A, pair with B: click the account button at the bottom of the sidebar
   rail, choose **Open a Zode on Your Account…**, then **Pair…** next to B, and
   confirm the six digits on both machines.
4. Both machines must run the same version of Zode.

The two machines talk through the zodekit.com relay, end-to-end encrypted, so
they do not need to be on the same network or reachable by SSH. A paired Zode
can already open any folder and terminal on B, so running things there needs
no further permission.

## Run a task on B

The quickest way needs no settings: open the task picker (**Spawn Task**, or
`task: spawn` in the command palette), choose B in the **Run on** menu at its
bottom, then pick the task. The menu lists the Zodes you are paired with, and
offers **This Machine** and **As Set in the Task**, the default. Zode keeps the
choice for the next tasks you run until you quit, and shows it in the menu.

To have a task always run on B, give it an `executor`: the name B has on your
account.

```json [tasks]
[
  {
    "label": "build",
    "command": "cargo build",
    "executor": "my-windows-pc"
  }
]
```

When you run it, Zode connects to B, copies every file you saved since the
last run, and only then starts the task there, so the build always sees what
you saved. Paths in the command, its arguments, its environment and its
working directory that point into the project are changed to the copy on B.
The task runs with B's own environment (its `PATH` and toolchains); this
machine's environment variables are not sent.

`"executor": "local"`, or no `executor`, runs the task here as before.

Paths B prints, such as compiler errors, open the file here when you Cmd-click
(Ctrl-click on Linux and Windows) them.

## Open a terminal on B

In the terminal panel, click **+** and choose **New Terminal on _name_**, or
right-click inside a terminal and choose it there. The terminal opens in B's
copy of the project. The list shows the Zodes you are paired with; it is read
again each time a menu opens, and fills in as soon as the answer arrives.

## Run a language server on B

Set `executor` in the server's settings. The server then runs on B against the
copy, and the editor here uses it as it would a local one: hover, completion,
go to definition, rename, diagnostics.

```json [settings]
{
  "lsp": {
    "rust-analyzer": {
      "executor": "my-windows-pc"
    }
  }
}
```

The server is not looked for on this machine, so it only needs to be installed
on B. Zode runs the server's name as a command there; when the command is
different or not on B's `PATH`, set it, read as a path on B:

```json [settings]
{
  "lsp": {
    "rust-analyzer": {
      "executor": "my-windows-pc",
      "binary": {
        "path": "C:\\Users\\me\\.cargo\\bin\\rust-analyzer.exe",
        "arguments": []
      }
    }
  }
}
```

When an answer points at a file that exists only on B, such as a library's
source, Zode copies that file here so it opens. Changes you make to such a
copy stay here.

## Open a dev server running on B

Cmd-click (Ctrl-click on Linux and Windows) a `localhost`, `127.0.0.1` or
`[::1]` link that a terminal on B printed, such as `http://localhost:5173`. Zode forwards that
port of B to this machine and opens the page, in the
[in-IDE browser](./browser.md) unless you set links to open in your default
browser. It uses the same port number here when it is free, and another one
otherwise. Forwards last as long as the connection to B.

Forwards listen only on this machine's loopback, and B connects only to its
own loopback, so nothing else on either network can use them.

## Debug a program running on B

Start the debug adapter on B in server mode with a task that has an
`executor`, then forward its port with the `execution_host::ForwardPort`
action, for example from a key binding:

```json [keymap]
[
  {
    "bindings": {
      "cmd-alt-p": [
        "execution_host::ForwardPort",
        { "host": "my-windows-pc", "port": 9229 }
      ]
    }
  }
]
```

Then connect to it with `tcp_connection` in a debug configuration, and tell
the adapter how paths on B map to this machine with its own setting
(`pathMappings`, `sourceMap` or `localRoot`/`remoteRoot`, depending on the
adapter):

```json [debug]
[
  {
    "label": "Attach to the app on B",
    "adapter": "JavaScript",
    "request": "attach",
    "tcp_connection": { "host": "127.0.0.1", "port": 9229 },
    "localRoot": "$ZODE_WORKTREE_ROOT",
    "remoteRoot": "C:\\Users\\me\\AppData\\Local\\Zode\\execution-mirrors\\<id>"
  }
]
```

The copy's folder on B is shown in the working directory of any terminal you
open on B.

## What is copied

- Every file of the project that git does not ignore, byte for byte, line
  endings included.
- Not copied: ignored files (`target/`, `node_modules/`, build output), the
  `.git` folder, symbolic links, and files larger than 64 MiB. Install
  dependencies on B itself, for example with a task.
- Not copied either: files that match your `private_files` setting, which by
  default covers `.env*` files, keys and certificates. This holds even when git
  does not ignore them, so a secret never leaves this machine on its own. When
  a build on B needs one, put it there by hand, in the copy's folder (shown in
  the working directory of a terminal on B). Zode only deletes files it copied
  itself, so it stays.
- Also left out: a file whose name Windows cannot keep, such as `con.txt`,
  `aux.rs`, `COM1`, a name ending in a dot or a space, or one containing
  `< > " | ? * : \`. The copy is the same on every machine, so this holds
  whichever system B runs. The rest is copied, the sync does not fail, and the
  log (`zode: open log` in the command palette) names each file left out and
  why. Rename the file to have it copied.

A file that was copied and then can no longer be, because it grew past the
limit or cannot be read, is removed from the copy, so a build on B never uses
an old version of it.

Copies live on B in Zode's data folder, under `execution-mirrors`
(`%LOCALAPPDATA%\Zode\execution-mirrors` on Windows), one folder per project.
Zode only ever writes or deletes there, and only deletes files it copied
itself: what a build creates in the copy is kept. A copy stays after you
disconnect, so the next connection only sends what changed; delete its folder
to remove it.

## Status and errors

While a project uses B, the status bar shows B's name, and the progress of a
copy (`syncing 120/5000`) while one runs. If copying fails, it says so, with
the reason in its tooltip.

If B cannot be used when you run a task (offline, not paired, unknown name),
Zode says why and offers **Run on This Machine**, which runs that task here
once. It never falls back to this machine on its own, since the result could
differ.

The connection to B closes ten minutes after the last terminal, task or
language server on it ends.

## Measure the connection

To check whether the connection to B is fast enough, open a project on B with
**Open a Project on**, then run `execution host: measure connection` from the
command palette in that window. It reports round trips, how long a saved file
takes to land on B, transfer rates and an estimate of the first copy of a
200 MB project, and copies the result to the clipboard.

## What pairing allows

Pairing two machines gives the paired Zode shell-level access to B, as a
terminal on B would: it can run any command there, read any file your user on
B can read, and connect to any port on B's loopback. Zode does not narrow this
to the project's copy, so pair only machines you trust, and unpair the ones you
no longer use. Other accounts and other devices cannot reach B this way.

Zode still limits what one session can pile up on B: at most 64 processes and
connections at once, and no more than 16 MiB of input waiting for a process
that has stopped reading. Everything a session started on B is ended when its
connection closes. B also opens at most 64 project copies from the time Zode
starts there, whichever connections ask; restart Zode on B to open others.

## Limits

- Each project that runs something on B uses one of B's four connections.
- Data through the relay counts against your plan: on the Free plan, 5 GiB a
  day. The first copy of a large project uses the most; later copies send
  only what changed.
- Language servers answer more slowly than locally, by the round trip to B.
- Language servers are not downloaded to B for you.
- Read, write and execute permissions are copied from a Mac or Linux machine to
  one that has them; a Windows machine has none to give, so scripts copied from
  it need `chmod +x` on B.
- Debug adapters run on B only as described in
  [Debug a program running on B](#debug-a-program-running-on-b).
