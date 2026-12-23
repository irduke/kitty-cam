# Working on it from afar

| To | Use |
|---|---|
| Update the Pi | Merge to `main`, and it is on the Pi within minutes |
| Try a branch on the Pi | GitHub, Actions, `test`, Run workflow, and pick the branch |
| See logs and health | GitHub, Actions, `pi`, Run workflow |

This needs no open port, and never carries video or logins. It depends on GitHub's servers, unlike
kitty-cam itself, so leave it out if you do not want that.

## Set it up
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

This updates only kitty-cam. `sudo apt install unattended-upgrades` keeps the system's security
updates coming.

## Try it before you leave
- [ ] Run the `pi` workflow and read the log
- [ ] Run the `test` workflow on `main`, and see it deploy
- [ ] Restart the Pi, and run the `pi` workflow again
