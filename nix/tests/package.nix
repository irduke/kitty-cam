# The program passes its own tests, and has the web app inside.
{ pkgs, kitty-cam }:
assert kitty-cam.doCheck;
pkgs.runCommand "package-test"
  {
    nativeBuildInputs = [
      kitty-cam
      pkgs.curl
    ];
  }
  ''
    site=http://127.0.0.1:8080
    kittycam --data-dir "$TMPDIR/data" serve &
    page=$(curl -fsS --retry 10 --retry-connrefused $site)
    [[ $page == *'<title>kitty-cam</title>'* ]]
    script=$(grep -o '/assets/[^"]*\.js' <<<"$page")
    curl -fsS --output /dev/null "$site$script"
    touch $out
  ''
