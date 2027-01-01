# A phone pairs with the service and watches, and nobody else gets in.
{
  pkgs,
  module,
  kitty-cam,
}:
let
  e2e = pkgs.runCommand "e2e" { } ''
    cp -r ${../../e2e} $out
    chmod +w $out
    ln -s ${pkgs.playwright-test}/lib/node_modules $out/node_modules
  '';

  oddName = "name=cat%20cam";

  secret = "KITTYCAM_UPDATE_LINK=https://example.com/secret";

  # What the service may do, written out again, so that loosening it takes a change to a test.
  confined = pkgs.writeText "confined.service" ''
    [Service]
    ExecStart=${pkgs.coreutils}/bin/true
    User=kittycam
    SupplementaryGroups=video render
    StateDirectory=kittycam
    StateDirectoryMode=0700
    RuntimeDirectory=kittycam
    RuntimeDirectoryMode=0750
    UMask=0077
    KillMode=mixed
    Restart=always
    RestartSec=3
    AmbientCapabilities=CAP_NET_BIND_SERVICE
    CapabilityBoundingSet=CAP_NET_BIND_SERVICE
    NoNewPrivileges=yes
    ProtectSystem=strict
    ProtectHome=yes
    PrivateTmp=yes
    ProtectKernelTunables=yes
    ProtectKernelModules=yes
    ProtectKernelLogs=yes
    ProtectControlGroups=yes
    ProtectHostname=yes
    RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK
    RestrictNamespaces=yes
    RestrictSUIDSGID=yes
    LockPersonality=yes
    SystemCallArchitectures=native
    SystemCallFilter=@system-service
    SystemCallErrorNumber=EPERM
    ProtectProc=invisible
  '';

  # Browsers refuse video from port 443 of a private address, like the ones that machines have here.
  publicAddress = address: {
    networking.interfaces.eth1.ipv4.addresses = [
      {
        inherit address;
        prefixLength = 24;
      }
    ];
  };
in
pkgs.testers.runNixOSTest {
  name = "kitty-cam";
  globalTimeout = 600;

  nodes.server = {
    imports = [
      module
      (publicAddress "203.0.113.1")
    ];
    services.kitty-cam = {
      enable = true;
      # What the check of the package builds. By itself, the module would build it again without tests.
      package = kitty-cam;
      origin = "http://localhost:443";
      # systemd reads a % itself, and links to network cameras have them.
      camera.source = "videotestsrc is-live=true ${oddName} ! video/x-raw,width=1280,height=720";
      helpers = [ "reporter" ];
    };
    # Only for the end, because the camera then never rests.
    specialisation.all-day.configuration.services.kitty-cam = {
      catDetection = "all-day";
      keepPictures = true;
      wrapUp.schedule = "Sun 18:00";
    };
    users.users.visitor.isNormalUser = true;
    users.users.reporter.isNormalUser = true;
    # The secret link may be put in place before the service has ever run, by root.
    systemd.tmpfiles.rules = [
      "d /var/lib/kittycam 0755 root root"
      "f /var/lib/kittycam/environment 0644 root root - ${secret}"
    ];
  };

  nodes.phone = {
    imports = [ (publicAddress "203.0.113.2") ];
    virtualisation = {
      cores = 2;
      memorySize = 2048;
    };
    environment = {
      systemPackages = [
        pkgs.playwright-test
        pkgs.socat
      ];
      variables.PLAYWRIGHT_BROWSERS_PATH = pkgs.playwright-driver.selectBrowsers {
        withChromium = false;
        withFirefox = false;
        withWebkit = false;
      };
    };
  };

  testScript = ''
    import re
    from pathlib import Path

    main_pid = "$(systemctl show --property MainPID --value kittycam)"
    camera = f"pgrep --parent {main_pid}"

    start_all()
    server.wait_for_unit("kittycam")
    # Started is not ready yet.
    server.wait_until_succeeds("kittycam phones")
    server.wait_for_open_port(443)

    with subtest("a phone pairs and sees the camera"):
        # Browsers only allow passkeys on https or localhost. The video still goes straight to the server.
        phone.succeed("socat TCP-LISTEN:443,fork,reuseaddr TCP4:server:443 >/dev/null 2>&1 &")
        phone.wait_for_open_port(443)
        link = re.search(r"http\S+#pair=\S+", server.succeed("kittycam pair"))
        assert link
        watch = f"PAIRING_LINK='{link[0]}' playwright test -c ${e2e}/nixos --timeout 240000 --output /tmp/results"
        phone.succeed(f"({watch} && touch /tmp/finished) >/dev/console 2>&1 &")
        phone.wait_for_file("/tmp/watching", timeout=90)

    with subtest("the camera is the one in the settings"):
        server.succeed(f"tr '\\0' '\\n' </proc/$({camera})/cmdline | grep -Fx '${oddName}'")

    with subtest("a camera that dies is started again for whoever watches"):
        first = server.succeed(camera).strip()
        server.succeed(f"kill -KILL {first}")
        server.wait_until_succeeds(f"{camera} | grep -vx {first}", timeout=30)
        phone.succeed("touch /tmp/after-watching")

    with subtest("the camera rests while nobody watches, and films again for the next look"):
        phone.wait_for_file("/tmp/gone", timeout=60)
        problems = server.succeed("journalctl -u kittycam").count("camera command")
        server.wait_until_fails(camera, timeout=90)
        # A camera that fails is also gone for a moment, but the log says so.
        assert server.succeed("journalctl -u kittycam").count("camera command") == problems, "it failed instead"
        phone.succeed("touch /tmp/after-gone")
        phone.wait_for_file("/tmp/finished", timeout=60)

    with subtest("the firewall opens port 443 and nothing else"):
        rules = server.succeed("iptables -S nixos-fw")
        opened = re.findall(r"-p (\w+) .*--dports? (\S+)", rules)
        assert sorted(opened) == [("tcp", "443"), ("udp", "443")], rules

    with subtest("paired phones and the secret link outlive a restart"):
        server.succeed("systemctl restart kittycam")
        server.wait_until_succeeds("kittycam phones | grep 'My iPhone'")
        server.succeed(f"grep -zx ${secret} /proc/{main_pid}/environ")

    with subtest("another user can neither look inside nor pair a phone"):
        state = server.succeed("stat -c '%U %a' /var/lib/kittycam").strip()
        assert state == "kittycam 700", state
        server.fail("su visitor -c 'cat /var/lib/kittycam/environment'")
        server.fail("su visitor -c 'kittycam pair'")

    with subtest("a helper can send notifications, within a limit that root does not have"):
        notify = "kittycam notify --title 'Cat spotted'"
        for _ in range(10):
            server.succeed(f'su reporter -c "{notify}"')
        server.fail(f'su reporter -c "{notify}"')
        server.succeed(notify)
        for sender in ["reporter", "root"]:
            server.succeed(f"journalctl -u kittycam | grep '{sender} sent \"Cat spotted\"'")

    with subtest("a helper can start the camera without a phone"):
        socket = server.succeed("stat -c '%U %G %a' /run/kittycam/film.sock").strip()
        assert socket == "kittycam kittycam 660", socket
        server.wait_until_fails(camera, timeout=90)
        film = "kittycam film --minutes 1"
        reply = server.succeed(f'su reporter -c "{film}"').strip()
        assert reply == "Filming for 1 min.", reply
        server.wait_until_succeeds(camera, timeout=30)
        server.succeed("journalctl -u kittycam | grep 'reporter .*1 min'")

    with subtest("a helper can do nothing else, and another user cannot even do that"):
        assert set(server.succeed("id -nG reporter").split()) == {"users", "kittycam"}
        for user, command in [
            ("reporter", "kittycam pair"),
            ("reporter", "kittycam phones"),
            ("reporter", "kittycam revoke 'My iPhone'"),
            ("reporter", "kittycam wrap-up"),
            ("reporter", "ls /var/lib/kittycam"),
            ("reporter", "cat /var/lib/kittycam/phones.json"),
            ("reporter", "touch /run/kittycam/other.sock"),
            ("visitor", notify),
            ("visitor", film),
        ]:
            problem = server.fail(f'su {user} -c "{command}" 2>&1')
            assert "Permission denied" in problem, f"{user}, {command}: {problem}"
        server.succeed("kittycam phones | grep 'My iPhone'")

    with subtest("a fresh install starts without a secret link"):
        server.succeed("systemctl stop kittycam", "rm -r /var/lib/kittycam", "systemctl start kittycam")
        server.wait_until_succeeds("kittycam phones")

    with subtest("the service is confined, and systemd understands all of its unit"):
        # systemd only warns about misspelt settings, so any remark about this unit is a failure.
        remarks = server.succeed("systemd-analyze verify --man=no kittycam.service 2>&1 || true")
        assert "kittycam" not in remarks, remarks
        server.succeed("cp ${confined} /run/systemd/system/confined.service", "systemctl daemon-reload")
        settings = set(re.findall(r"^(\w+)=", Path("${confined}").read_text(), re.M))
        # Anything else that the unit or a drop-in sets could loosen it.
        _, *sections = re.split(r"^\[(\w+)\]$", server.succeed("systemctl cat kittycam"), flags=re.M)
        service = "".join(body for name, body in zip(sections[::2], sections[1::2]) if name == "Service")
        names = set(re.findall(r"^([\w-]+)=", service, re.M))
        changed = names ^ settings ^ {"Environment", "EnvironmentFile"}
        assert not changed, f"set or missing against expectations: {changed}"
        # systemctl shows the time under another name.
        settings = settings - {"ExecStart", "RestartSec"} | {"RestartUSec"}
        for setting in sorted(settings):
            ours, expected = (
                server.succeed(f"systemctl show --property {setting} {unit}")
                for unit in ["kittycam", "confined"]
            )
            assert ours == expected != "", f"{ours.strip()} instead of {expected.strip()}"

    with subtest("the wrap-up has its time, and may reach the service"):
        server.succeed("/run/booted-system/specialisation/all-day/bin/switch-to-configuration test")
        timer = server.succeed("systemctl show --property TimersCalendar kittycam-wrap-up.timer")
        assert "Sun *-*-* 18:00:00" in timer, timer
        server.wait_until_succeeds("kittycam phones")
        server.succeed("systemctl start kittycam-wrap-up")

    with subtest("pictures are kept where only kitty-cam and root can read them"):
        directory = "/var/lib/kittycam/pictures"
        server.wait_until_succeeds(f"ls {directory}/*.jpg", timeout=120)
        picture = server.succeed(f"ls {directory}/*.jpg").split()[0]
        # A JPEG file starts so.
        assert server.succeed(f"head -c 3 {picture} | od -An -tx1").split() == ["ff", "d8", "ff"]
        for path, expected in [(directory, "kittycam 700"), (picture, "kittycam 600")]:
            found = server.succeed(f"stat -c '%U %a' {path}").strip()
            assert found == expected, f"{path}: {found}"
        for user in ["visitor", "reporter"]:
            for command in [f"ls {directory}", f"cat {picture}"]:
                problem = server.fail(f'su {user} -c "{command}" 2>&1')
                assert "Permission denied" in problem, f"{user}, {command}: {problem}"
  '';
}
