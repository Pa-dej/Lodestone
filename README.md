<div align="center">
  <img src="assets/readme/banner.svg" alt="Lodestone — Simple Minecraft Server Launcher by padej_" width="900">
</div>

Lodestone is a Windows desktop app for people who run Minecraft servers and proxies on their own machines. Create a server, follow its startup in a terminal, and manage it from the system tray while you play.

## Features

- Download and configure Vanilla, Paper, Purpur, Fabric, Quilt, Forge, Folia, Velocity, Waterfall, and BungeeCord.
- Drag server cards into your preferred order. Each card gives you access to the server folder, settings, and console.
- Track startup and restart progress. Lodestone watches the new process for a readiness message before marking the server as running.
- Send commands through tabbed terminals. Closing a running server’s tab hides the session. Select **Console** on its card to reopen it.
- Right-click the tray icon and hover over one of the five most recently launched servers to start, stop, or restart it.

## Quick Start

Use Windows with stable Rust, Cargo, the MSVC build tools, and the Windows SDK. Install a Java version compatible with your Minecraft version and put `java` on your `PATH`. Downloading server software requires an internet connection.

1. From the repository root, run the launcher.

   ```powershell
   cargo run --locked
   ```

2. The **Servers** view opens. If you prefer English, select **Settings** in the sidebar and change the language.
3. Select **Add server**, enter a name, choose the server software and version, and check the port and memory allocation. Review the Minecraft EULA before selecting **Create**. Creating a Minecraft server accepts the EULA.
4. Select **Start** on the new card. Open **Console** to follow the log as the status changes from **Starting…** to **Running**.

To build the optimized executable at `target/release/lodestone.exe`, run the following command.

```powershell
cargo build --release --locked
```

## Documentation

The [kit-ui guide](ui/README.md) covers the GPUI components and their integration.

## Configuration

Use **Settings** to choose the language and theme, configure automatic startup, and decide whether closing the window minimizes Lodestone to the tray. You can also choose whether quitting terminates the server processes.

Lodestone normally stores its data in `%APPDATA%\Lodestone` on Windows.

| Path | Contents |
| --- | --- |
| `servers.json` | Server profiles and their directory paths |
| `settings.json` | Preferences, card order, and launch history |
| `servers\` | Server files, worlds, and configuration |

Use the pencil icon on a server card to edit its profile or open the `server.properties` editor. Proxies use their own configuration files.

## Architecture

The [Rust application](src/app.rs) connects the [server engine](src/engine) to the [GPUI interface](src/views.rs). The [terminal component](ui/src/console) uses Windows ConPTY to run Java through `cmd.exe` in each server directory. The repository includes local copies of [GPUI](vendor/gpui) and [Taffy](vendor/taffy).

### Tests

Run the standard tests with `cargo test --locked`. The full suite needs a Windows desktop session and a JDK with `java`, `javac`, and `jar` on your `PATH`.

```powershell
cargo test --locked -- --include-ignored --test-threads=1
```

The tests use a temporary profile and a small Java fixture to exercise the server lifecycle without downloading Minecraft.
