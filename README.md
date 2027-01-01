<p align="center"><img src="design/logo/wordmark.svg" alt="Trixtr" height="120"></p>

Trixtr (say "Trickster") is a comic book library you host yourself. It scans your folders, shows your comics like a streaming service, and remembers where everyone left off. It reads them panel by panel and can download the issues you are missing.

## What it does

- **Reads CBZ, CBR and PDF files**, and works out the series, run and number from their names or their `ComicInfo.xml`.
- **Groups comics** as series, runs and issues. Collected editions have a shelf of their own.
- **Guided reading**: the view moves from panel to panel, in reading order, and its frame takes each panel's shape. Whole pages, full width and two pages side by side work too, and manga reads right to left.
- **Remembers the page and the panel**, for each person.
- **Fills in details** from Comic Vine and, optionally, Metron.
- **Follows runs**, and gets new and missing issues from your Newznab indexers with its own Usenet downloader.
- **Organizes files** into tidy folders. You approve every move first and can undo it later. It never overwrites or deletes a comic.

CB7 and CBT files are listed but can't be opened.

## Running it

Get the newest version from the [releases page](https://github.com/Drew-Chase/trixtr/releases/latest), or with the commands below. Then open <http://localhost:3699>, make the admin account and add the folder your comics are in.

### Windows

Run `trixtr-…-windows-x86_64-setup.exe`, or the `.msi` if you prefer. Neither needs admin rights. Trixtr starts when you sign in, in a minimized window; closing that window stops it.

The `portable.zip` needs no installing: unpack it and start `trixtr.exe`.

### Linux

```sh
curl -fsSL https://github.com/Drew-Chase/trixtr/releases/latest/download/installer.sh | sh
```

This installs Trixtr for you and runs it as a service. Run as root, it makes a service for the whole system, with a user of its own that has to be able to read your comics. To see its options, or to remove Trixtr:

```sh
curl -fsSL https://github.com/Drew-Chase/trixtr/releases/latest/download/installer.sh | sh -s -- --help
curl -fsSL https://github.com/Drew-Chase/trixtr/releases/latest/download/installer.sh | sh -s -- --uninstall
```

It needs an x86_64 or ARM64 system with glibc 2.39 or newer, such as Ubuntu 24.04, Debian 13 or Fedora 40. On older ones, use Docker.

### Docker

```sh
docker run -d --name trixtr -p 3699:3699 -v trixtr-config:/config -v /path/to/comics:/comics --restart unless-stopped ghcr.io/drew-chase/trixtr:latest
```

It runs as user 568. That user needs to be able to read your comics, and to write to their folder if Trixtr should organize or download into it. Choose another user with `--user`.

| Folder in the container | Holds |
|---|---|
| `/config` | Settings, the database, pictures and logs. Keep this one, or everything is lost with the container |
| `/comics` | Your comics. Add it as a library in the settings. Any name works, and you can add more than one |
| `/downloads` | Optional. Downloads go to `/config/downloads` unless you choose folders in the downloader's settings |

On TrueNAS, add these as host paths, such as `/mnt/tank/trixtr` for `/config`, and give the `apps` user (568) the Modify permission on them.

### From source

You need Rust 1.92 or newer, Node.js, [pnpm](https://pnpm.io) and [just](https://just.systems).

```sh
just build
```

This makes one program with everything in it, `target/release/trixtr`.

## Updating

Admins see a notice when a new version is out. On Windows and Linux, Trixtr downloads it, checks it and restarts when you choose **Update now**. It can also do that by itself while nobody is reading: see Updates in the settings. Each download is checked against the checksums published with it.

A container can't replace itself, so there the notice shows the commands:

```sh
docker compose pull && docker compose up -d
```

## Setting it up

Everything here is optional and is found under Settings.

| For | You need |
|---|---|
| Names, covers and descriptions | A free [Comic Vine API key](https://comicvine.gamespot.com/api/) |
| A second source of details | A free [Metron](https://metron.cloud) account |
| Downloading | A Usenet provider and an indexer, such as NZBGeek |
| Better panel finding | The PanelGlide model, a 127 MB download from the settings |
| Repairing damaged downloads | `par2` on the computer (the Docker image has it) |

Panels are found on your own computer. Without the model, Trixtr looks for the white space between them. Pages it isn't sure about are shown whole, and you can correct the panels of any page in the reader.

To reach Trixtr from outside your home, put it behind a reverse proxy with HTTPS.

| Variable | Sets | Default |
|---|---|---|
| `TRIXTR_PORT` | The port | `3699` |
| `TRIXTR_CONFIG_DIR` | The folder for settings, the database, pictures and logs | `%APPDATA%\trixtr` or `~/.config/trixtr` |

## Working on it

`just dev` starts the server with live reloading, `just test` runs the tests and `just lint` checks the code. What is planned is on the [roadmap](https://github.com/users/Drew-Chase/projects/16).

## License

GPL-3.0-or-later. Panel finding can use [PanelGlide](https://huggingface.co/nirmoh/panelglide) (Apache 2.0), which was trained with the Manga109-s dataset.
