# Omatalk

Local text-to-speech for [Omarchy](https://omarchy.org). Select text, press F8,
and hear it read back. Speech runs on your CPU with
[Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M), with no network calls
at runtime. Hear every voice on the [project site](https://omatalk.zerobearing.com).

```sh
curl -fsSL https://omatalk.zerobearing.com/install.sh | bash
```

The command downloads the `omatalk-bin` package from the latest GitHub
Release, checks its SHA-256, installs it with `sudo pacman -U`, and runs
`omatalk setup`. To check the package yourself first, see
[Install by hand](#install-by-hand).

The package installs the Daemon, which does the speaking, and its systemd
unit. `omatalk setup` does the rest for your user: it downloads the models
(about 355MB), enables the service, asks before it binds F8, and adds the bar
plugin, which is the megaphone and voice panel. The package carries the plugin
and `omatalk setup` links it into `~/.config/omarchy/plugins/`, replacing a
copy you added from the Omarchy Marketplace. If F8 is taken, it prints a
command to paste instead. `omatalk setup` is safe to run again.

Why not `omarchy pkg add omatalk-bin`? Omarchy's package repository (OPR) is
still reviewing the package. Once it is in, `omarchy pkg add` and
`omarchy update` take over.

Installed with the old curl command? Run the same command once more, or
`omatalk upgrade`. Either installs the package, removes the files the curl
installer left, and keeps your models, config, and F8 binding.

## Use it

Highlight text anywhere and press F8. Omatalk reads the selection, or the
clipboard if nothing is selected. Speech starts about a third of a second after
the press and streams as it is synthesized.

Press F8 while it is speaking to interrupt. If the selection is the same or
empty, speech stops. If it changed, the new text replaces the old.

The megaphone in the bar uses the normal color when ready, the accent color
while speaking, and red when the Daemon reported an error or the bar lost it for
more than 3 seconds. Click it to set the voice, speed, media pause, and wake
lead. Picking a voice speaks a short sample.

A new install places the megaphone behind the bar's tray chevron, so open the
chevron to see it. A bar that already carries the megaphone keeps it where it
is. To move it, run `omarchy bar move zerobearing.omatalk --section tray`, or
`--section right` for the bar itself.

![Omatalk's config panel: voice, speed, and playback](public/images/omatalk-config-panel.png)

From a terminal:

```sh
omatalk speak                        # capture and speak (what the hotkey runs)
omatalk speak "text here"            # speak given text
omatalk speak --voice af_bella "hi"  # speak once in a voice, default unchanged
omatalk stop                         # cut off the current speech
omatalk status                       # idle | speaking | error
omatalk version                      # print the installed release
omatalk setup                        # models, service, F8, bar plugin (safe to rerun)
omatalk config get [--json]          # print the effective config
omatalk config set voice af_bella    # set the voice
omatalk config set speed 1.25        # set the speed (0.5-2.0)
omatalk config set pause_media false # keep media playing while it speaks
omatalk config set wake_lead_ms 650  # Bluetooth and HDMI wake lead (0-2000, 0 is off)
omatalk config set unload_after_min 5 # free the model after 5 idle minutes (0-60, 0 is off)
omatalk config voices [--json]       # list voice names
```

## Render a voiceover

`omatalk render --out PATH [--voice NAME] [--speed N] [TEXT...]` writes a
whole script to a WAV file. It takes the text from its arguments or, with
none, from stdin:

```sh
omatalk render --out talk.wav < script.txt
omatalk render --out talk.wav --voice af_bella --speed 0.95 "Welcome to the demo."
```

Render favors quality over latency. It never talks to the Daemon, so it works
with the Daemon stopped, but it loads its own copy of the model. A blank line
in the script is a beat: sentences get a short pause, and a paragraph gets a
longer one. A single newline does not break a paragraph. Speed defaults to
`1.0`, not your configured speed, because that is a listening preference. The
voice defaults to your configured one.

Render holds all audio in memory until it writes the file. Expect a peak of
about 920 MiB plus 3 MiB per minute of audio (1.1 GiB for 60 minutes), on top
of the Daemon, and about 10 seconds of render time per minute of audio.

Render writes WAV only (16-bit mono, 24 kHz) and refuses any other
extension. Convert with ffmpeg:

```sh
ffmpeg -i talk.wav talk.mp3
```

The file appears only when the whole render succeeds. A failed render leaves
an existing file untouched. `--out` replaces its target (a symlink is replaced,
not followed), and the new file gets default permissions. On success it prints
the path and the audio's length.

## Config

The panel and `omatalk config set` save to `~/.config/omatalk/config.toml`.
The panel sets voice, speed, media pause, wake lead, and `unload_after_min`,
and `config set` sets the same keys. Edit the file by hand for the rest. The
file does not exist until you set something, and every key is optional. Each
press reads the file again, so changes apply to the next press with no restart.
A change to `unload_after_min` through the panel or `config set` applies at
once, with no press. A hand edit of it applies at the next press.

| Key | Default | What it does |
|---|---|---|
| `voice` | `"af_heart"` | Voice for every Utterance. `omatalk config voices` lists the names. |
| `speed` | `1.0` | Speech rate, 0.5 to 2.0. |
| `wake_lead_ms` | `650` | Silence before speech on a suspended Bluetooth or HDMI sink, 0 to 2000. 0 turns it off. See [Bluetooth and HDMI audio](#bluetooth-and-hdmi-audio). |
| `unload_after_min` | `0` | Minutes of silence after which the Daemon unloads the model and gives its memory back, 0 to 60. 0 never unloads. See [Low-memory machines](#low-memory-machines). |
| `capture_primary` | `["wl-paste", "--primary"]` | Command that prints the selection. |
| `capture_clipboard` | `["wl-paste"]` | Command that prints the clipboard, used when nothing is selected. |
| `player` | `["pw-cat", "-p", "--raw", "--format", "s16"]` | Command that plays raw s16le mono from stdin. Omatalk appends `--rate 24000 --channels 1 -`. |
| `notify` | `["notify-send", "Omatalk"]` | Command for desktop notifications. The message is appended as the last argument. |
| `sink_probe` | `["pactl"]` | pactl-compatible command for the sink check. Omatalk appends `get-default-sink`, then `list sinks short`. |
| `pause_media` | `true` | Pause media players (MPRIS) that are playing when speech starts, and resume them when it ends. |
| `media_bus` | `["busctl", "--user"]` | busctl-compatible command on the session bus, used by `pause_media`. |
| `lang` | `"en-us"` | Accepted for compatibility. Every value reads as `en-us`, the only language. |

Commands are lists of strings, not shell lines. A bad value makes the press
fail with a notification naming the key, for example
`config.toml: speed must be between 0.5 and 2.0`. Unknown keys are ignored.

## Low-memory machines

The Daemon holds the speech model in memory, about 490 MB. On a machine that is
short on RAM and speaks now and then, let it give that back:

```sh
omatalk config set unload_after_min 5
```

After that many minutes without speech (1 to 60), the Daemon drops the model
and falls to about 50 to 85 MB. The next press loads it again, and the first audio
comes after about 0.7 s instead of 0.3 s. `omatalk status` reads `idle` the
whole time, and `journalctl --user -u omatalk.service` shows `model unloaded`
and `model loaded in N ms`. The default, 0, never unloads.

Measured on a Ryzen 7 7840HS with an NVMe disk: 15 reloads, press to first
audio 696 to 714 ms (median 704 ms), of which the load is about 395 ms. The
unloaded floor was usually 53 to 55 MB. About one unload in three sat at 70
to 85 MB, and the next one fell back to 55 MB, so the floor does not grow. With
the model file evicted from the page cache first (`dd iflag=nocache`), a reload
takes about 30 ms more. A slower disk adds more.

The wait counts from the end of the last speech, or from Daemon start when
nothing has spoken. Changing it with the panel or `config set` applies at once:
a new wait that has already passed unloads the model now, and 0 cancels a
pending unload. An unloaded model stays unloaded until the next press. A hand
edit applies at the next press. A load that fails, for example when the model
file is gone, reports an error for that press, and the next press tries again.

## Bluetooth and HDMI audio

Bluetooth speakers and HDMI or DisplayPort monitors mute for about half a
second after they wake, and their sink suspends after 5 seconds of silence.
Analog speakers and headphones are not affected. Pick how Omatalk handles the
gap:

- By default, a press to a sleeping device waits about 0.65 s and the first word
  is intact. If it still clips, raise `wake_lead_ms` in steps of 100.
- With `wake_lead_ms = 0`, speech starts at once, but after 5 s of silence the
  first word may be lost.
- With sink suspend off, speech starts at once and nothing clips, but the device
  never sleeps. Create
  `~/.config/wireplumber/wireplumber.conf.d/51-disable-suspend.conf`, then run
  `systemctl --user restart wireplumber`:

```
monitor.alsa.rules = [
  {
    matches = [ { node.name = "~alsa_output.*" } ]
    actions = { update-props = { session.suspend-timeout-seconds = 0 } }
  }
]
monitor.bluez.rules = [
  {
    matches = [ { node.name = "~bluez_output.*" } ]
    actions = { update-props = { session.suspend-timeout-seconds = 0, node.suspend-on-idle = false } }
  }
]
```

## Install by hand

The install command pipes a script into bash. To check each step yourself,
download the package and its checksum, verify it, and install it. Run this in
an empty directory:

```sh
curl --proto =https -fLO https://github.com/zerobearing2/omatalk/releases/latest/download/omatalk-bin-x86_64.pkg.tar.zst
curl --proto =https -fLO https://github.com/zerobearing2/omatalk/releases/latest/download/omatalk-bin-x86_64.pkg.tar.zst.sha256
sha256sum -c omatalk-bin-x86_64.pkg.tar.zst.sha256
sudo pacman -U omatalk-bin-x86_64.pkg.tar.zst
omatalk setup
```

pacman installs the package's dependencies from your sync databases. If that
fails with a missing package, run `omarchy update` and try again.

## Upgrade and uninstall

To upgrade, run the install command again. It installs the latest release's
package, and the package's hook restarts a running Daemon on the new binary.
The bar plugin updates with the package, so it always matches the Daemon.
Upgrades never touch `config.toml`. Once OPR carries `omatalk-bin`,
`omarchy update` upgrades it with no command from you.

Remove it like any other Omarchy package:

```sh
omarchy pkg drop omatalk-bin
```

The drop stops and disables the service and removes the bar plugin link. Like
any package removal, it leaves your files in your home directory. To remove
them too, delete the models (~354MB) and your config:

```sh
rm -rf ~/.local/share/omatalk ~/.config/omatalk
```

Then delete the Omatalk `o.bind` line for F8 from `~/.config/hypr/bindings.lua`.

`omarchy plugin disable zerobearing.omatalk` hides only the megaphone. The
Daemon, models, and config stay, and F8 still speaks. `omatalk setup` leaves a
disabled plugin alone once it is linked.

## Build from source

This builds the `omatalk-bin` package from master and installs it. You need
Omarchy on x86_64.

Install the dependencies. The second line adds Rust only if you don't have
cargo:

```sh
omarchy pkg add base-devel git onnxruntime-cpu espeak-ng pipewire-audio libpulse wl-clipboard libnotify
command -v cargo >/dev/null || omarchy pkg add rust
```

Clone, build, install, and set up. Run the script as your user. It asks for
sudo when it installs the package:

```sh
git clone https://github.com/zerobearing2/omatalk.git
cd omatalk
scripts/dev-install.sh
omatalk setup
```

Use a full clone, because the package version comes from the git tags. To
update, run `git pull --tags && scripts/dev-install.sh` in the clone.

## Troubleshooting

**Red megaphone, or F8 says the Daemon is not running.** Check the Daemon, then
start it:

```sh
omatalk status
journalctl --user -u omatalk.service -b --no-pager -n 80
systemctl --user start omatalk.service
```

The bar reconnects by itself within a few seconds. If `omatalk status` works
and the megaphone stays red, run `omarchy restart shell`.

**The Daemon exits at startup with a library error.** Run
`omarchy pkg present onnxruntime-cpu espeak-ng`. The Daemon and `omatalk render`
load `libonnxruntime.so.1` and `libespeak-ng.so.1`. To use another onnxruntime
build, set `ORT_DYLIB_PATH` to its library with `systemctl --user edit
omatalk.service`.

## More

[Domain language](GLOSSARY.md), [design decisions](docs/adr/),
[bar plugin](plugin/zerobearing.omatalk/README.md), and the
[contributor guide](AGENTS.md).

The voice is [Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) by
[hexgrad](https://github.com/hexgrad/kokoro), through the ONNX export from
[kokoro-onnx](https://github.com/thewh1teagle/kokoro-onnx). Phonemes come from a
Rust port of [misaki](https://github.com/hexgrad/misaki) and the spaCy
`en_core_web_sm` tokenizer and tagger. Built for
[Omarchy](https://github.com/omacom/omarchy) by DHH. MIT license.
