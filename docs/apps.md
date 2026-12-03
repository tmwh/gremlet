# The desktop app and the phone

The web interface is the product, and two other surfaces are the same interface on a different machine: a Mac app that also *runs* work, and a phone that receives what needs a person. Both are the web client, so a guide to the web is a guide to them; what differs is what they can do around it, and what M1 does and does not prove about each.

## The Mac app

The desktop app is the whole web interface in a native shell (Tauri), connected to any instance by its URL. It is not a second client: the issue list, the drive, the inbox, the settings and the terminals are the web's, and everything the web app does, the app does — with system notifications, a tray, and deep links, so a notification opens the issue it is about in the app rather than a browser tab.

It also carries a worker, which is the reason to install it:

- **This computer** in the app pairs the Mac as your personal worker without a code typed anywhere, so the machine in front of you can run your teams' work. The worker appears in Workers with its inventory — operating system, CPU, memory, disk, and the harnesses it has — and stays online after you close the window, because it lives in the tray.
- Agents run in local folders as your own user, including a checkout you already have. Gremlet never resets, cleans or stashes over your uncommitted work: a run waits until the checkout is clean, and that is the whole of its behaviour on your files.
- The app's token lives in the macOS Keychain, not in a file, so the only thing that signs with that worker's key is the running app.

The first builds are unsigned and built for Apple Silicon, so macOS blocks them until you take one step — clear the quarantine mark, as the [install guide](deploy/install.md#5-install-the-desktop-app-macos) says. Signed builds, auto-update, and builds for Windows and Linux are P1 and not in M1.

## The phone

Gremlet is fully usable in a phone browser and installs as a web app from the instance's own address: Safari's **Add to Home Screen** on an iPhone, the browser's **Install app** command on Android. The installed app is the same interface at phone width — the inbox, live issues with output that arrives without a refresh, chat, comments, steering a run, usage, notifications and settings — and it receives **web push**, so an ask or an approval reaches the phone as a system notification that opens the exact issue and card it came from.

There is no native mobile app in M1, and no separate mobile push: what reaches the phone is web push through the installed app, registered from Settings → Notifications on that device, with the same rules that decide what also pushes for you anywhere. A React Native app and the stores are M3's; mobile push as its own channel is P1. [The inbox and notification rules](inbox.md) has the rest of that path.

## What M1 does not prove here, stated as limits

Two things about these surfaces are checks a person runs, not tests CI runs. They are recorded here as limits rather than as promises, because a reader deciding whether to rely on them should know exactly what stands behind them.

**Write confinement without a container, on a Mac.** When a personal worker runs a harness without a container, the operating system confines it instead: on macOS the harness runs under a Seatbelt profile that denies writes to the worker's copies of repositories — the write checkouts, the shared reader copies, and any checkout the worker registered — and allows only the run's own workspace and scratch path. That is the *reader half* of the design, and it is proven by a person, on a Mac, with two read-only teams sharing **one** copy of a tree: five write routes are attempted through the harness — an edit, a shell write, a staging and commit, a child process writing a file, and a write delegated to a subagent — and each must be refused by the OS sandbox while both readers' scratch stays writable (US-19.4 in [M1 acceptance](deploy/m1-acceptance.md)). CI cannot run it: there is no macOS runner on a pull request, and the container runtime it does prove is a different mechanism. It is also proven only for the harness versions the check exercised, which the recorded result names. Treat OS-level confinement on a Mac without a container as a claimed and person-verified property of those versions, not as something the pipeline enforces on every commit.

**The phone's own surface.** Nothing automated runs Gremlet on a phone. The manual case installs the app from the instance's HTTPS address, grants the OS notification permission, then reads the inbox, follows live output, comments and steers, and waits for a real push to a locked device that opens the right issue (US-21.2). A synthetic push does not count, and neither does a browser window resized to phone width. Treat the installed app on a real phone as verified by the person who recorded that result, not as covered by CI — and note that web push needs the instance to be reachable over HTTPS, which is what the install guide's TLS section is for.

Both limits are of the same kind as the rest of M1's: [M1 specification](m1-specification.md) section 7.2 lists what is deliberately left unverified, and these two are the part of it a person meets with a Mac and a phone in their hands.
