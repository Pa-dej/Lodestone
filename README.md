<div align="center">
  <img src="assets/readme/banner-origami.svg" alt="Lodestone, a Minecraft server launcher" width="900">
</div>

Lodestone is a desktop app for creating and managing Minecraft game servers and proxies. It brings server setup, runtime controls, and configuration into one interface.

## Features

- Create servers for Vanilla, Paper, Purpur, Fabric, Quilt, Forge, Folia, Velocity, Waterfall, and BungeeCord.
- Choose a server version and configure its port, memory, JVM arguments, and server properties.
- Start, stop, restart, and remove servers; organize them by dragging their cards.
- View live console output, send commands, and open a server's folder.

## Quick Start

### Prerequisites

- Node.js and npm
- Rust and Cargo
- Tauri's platform prerequisites for your operating system

### Run in development

```sh
npm install
npm run tauri dev
```

The Lodestone desktop window opens with the server dashboard.
