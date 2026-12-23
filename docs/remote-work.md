# Working on it from afar

Set this up once, while you are still next to the Pi. After that you ask Claude for changes in the
Claude app on your iPhone, from any network, and Claude makes them on the Pi.

| To | Use |
|---|---|
| Change settings, install things, find out what is wrong | Claude on the Pi: Code tab, Devices, your Pi |
| Change the code | Claude in the cloud, as before. Merging to `main` puts it on the Pi within minutes |
| Do both in one conversation | Claude in the cloud, and ask it to use the Pi's `kitty-cam` folder |
| See logs and health when Claude on the Pi is not there | Claude in the cloud, and ask it to run the `pi` workflow |

None of this needs an open port, and none of it carries video or logins. It does depend on the
servers of Anthropic and GitHub, unlike kitty-cam itself. Watching keeps working without them.

## 1. Claude on the Pi
This is [Remote Control](https://code.claude.com/docs/en/remote-control), a part of Claude Code. It
needs a Pi with 4 GB of memory or more, and a paid Claude plan. Install kitty-cam first, as in
[Setting up](setup.md). Then, as your own user on the Pi:

```
sudo apt install git gh
gh auth login
gh repo clone irduke/kitty-cam ~/kitty-cam
curl -fsSL https://claude.ai/install.sh | bash
cd ~/kitty-cam
~/.local/bin/claude auth login
~/.local/bin/claude remote-control
```

Answer yes to its questions, and check that the Pi appears in the Claude app under Code, Devices.
Then press Ctrl+C, and let it start with the Pi from now on:

```
systemctl --user enable --now ~/kitty-cam/deploy/claude.service
sudo loginctl enable-linger $USER
```

For most changes Claude needs `sudo`. If `sudo -k; sudo true` asks for your password, Claude cannot
use it, because nobody is there to type it. This lifts that:

```
echo "$USER ALL=(ALL) NOPASSWD: ALL" | sudo tee /etc/sudoers.d/claude
sudo chmod 440 /etc/sudoers.d/claude
```

**What this trusts:** Claude asks on your phone before it changes anything, unless you choose another
mode in the app. Whoever gets into your Claude account can say yes too, and so has your Pi. Protect
that account, and the email address it uses, with two-factor authentication. What Claude reads on the
Pi, such as logs, goes to Anthropic as part of the conversation. So does your DuckDNS token, if it
opens `/etc/kittycam.conf`.

**The login ends some day**, and only someone with a terminal on the Pi can renew it. To see when, ask
Claude on the Pi to run `claude auth status --text`. Before a long trip, renew it with
`~/.local/bin/claude auth login`. As a spare key,
[Raspberry Pi Connect](https://www.raspberrypi.com/software/connect/) gives you that terminal in
Safari: `sudo apt install rpi-connect-lite`, `rpi-connect on`, `rpi-connect signin`.

## 2. Deploys from GitHub
GitHub's own runner waits on the Pi for work. It only makes outgoing connections, and keeps itself
up to date. Install kitty-cam first, as in [Setting up](setup.md), then make a user for the runner:

```
sudo adduser --disabled-password --gecos "" deploy
sudo usermod -aG systemd-journal,video deploy
echo 'deploy ALL=(root) NOPASSWD: /usr/lib/kittycam/update' | sudo tee /etc/sudoers.d/kittycam
sudo -iu deploy
```

As that user, follow the repository's Settings, Actions, Runners, New self-hosted runner, for Linux
and ARM64. Stop before `./run.sh`, and add `--labels kitty-cam` to the `./config.sh` line. Then
`exit`, and let it start with the Pi:

```
sudo sh -c 'cd /home/deploy/actions-runner && ./svc.sh install deploy && ./svc.sh start'
```

Install the package you have once more, in the way that updates do. That keeps a copy to go back to:

```
sudo /usr/lib/kittycam/update ./kittycam_*_arm64.deb
```

Last, in Settings, Secrets and variables, Actions, Variables, add `DEPLOY_TO_PI` with the value
`true`.

An update that does not start, or keeps crashing, is undone by itself. The workflow then fails, so
GitHub emails you, and shows the log.

**What this trusts:** anyone who can push to the repository can run programs on the Pi as root, on
your home network. Keep the repository private, and use two-factor authentication on GitHub.

## 3. When the Pi itself hangs
- A smart plug that works from your phone can cut the power and give it back.
- `sudo apt install unattended-upgrades` keeps the system's security updates coming.

## Try it before you leave
- [ ] With Wi-Fi off on the phone, ask Claude on the Pi how kitty-cam is doing
- [ ] Ask it to restart the Pi, and see it come back under Devices within a few minutes
- [ ] Unplug the router for 15 minutes, and see it come back again
- [ ] In a cloud session, ask Claude to run `uptime` in the Pi's `kitty-cam` folder
- [ ] Run the `pi` workflow and read the log
- [ ] Run the `test` workflow on `main`, and see it deploy
