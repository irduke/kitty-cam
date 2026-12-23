# Working on it from afar

Set these up once, while you are still next to the Pi. After that you can change, deploy and repair
kitty-cam from your iPhone, because each covers for the other when something breaks.

| To | Use |
|---|---|
| Change the code | Claude Code or GitHub. Merging to `main` puts it on the Pi within minutes |
| Try a branch on the Pi | GitHub, Actions, `test`, Run workflow, and pick the branch |
| See logs and health | GitHub, Actions, `pi`, Run workflow. Claude can do this too |
| Get a shell | [connect.raspberrypi.com](https://connect.raspberrypi.com) in Safari |

The shell and the deploys need no open port, and never carry video or logins. Both do depend on a
company's servers, unlike kitty-cam itself, so leave out what you do not want.

## 1. A shell from anywhere
[Raspberry Pi Connect](https://www.raspberrypi.com/software/connect/) is free for personal use and
encrypted from end to end. It works even while kitty-cam or the router's settings are broken.

```
sudo apt install rpi-connect-lite
rpi-connect on
loginctl enable-linger
rpi-connect signin
```

`enable-linger` keeps it running after a restart. Turn on two-factor authentication for your
Raspberry Pi ID, because whoever has that account has your Pi.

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

**What this trusts:** anyone who can push to the repository can run programs on the Pi as root, on your home
network. Keep the repository private, and use two-factor authentication on GitHub.

## 3. When the Pi itself hangs
- A smart plug that works from your phone can cut the power and give it back.
- `sudo apt install unattended-upgrades` keeps the system's security updates coming.

## Try it before you leave
- [ ] With Wi-Fi off on the phone, open a shell with Connect
- [ ] Restart the Pi from that shell, and open it again
- [ ] Run the `pi` workflow and read the log
- [ ] Run the `test` workflow on `main`, and see it deploy
