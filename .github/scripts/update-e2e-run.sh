# Shell helpers of .github/workflows/update-test.yml (bash on Linux, macOS and Windows' Git Bash).
# Expects T (the test folder, with srv/ served on 127.0.0.1 and latest-<case>.json) and EXE (the
# installed copy's program). Source it, then: run_case <case>, wait_for_update.

# What finds a copy of the test app: on a Mac its full path, so a Numera installed beside it is
# never touched; on the CI's Linux the program's name (an AppImage runs from its own mount).
app_pattern() {
  if [[ "$(uname -s)" == Darwin ]]; then echo "$EXE"; else echo numera-app; fi
}

# Whether a copy of the test app runs (the single-instance plugin would hand a new start to it).
app_running() {
  if [[ "${OS:-}" == Windows_NT ]]; then
    tasklist //FI "IMAGENAME eq numera-app.exe" 2>/dev/null | grep -qi numera-app
  else
    pgrep -f "$(app_pattern)" > /dev/null 2>&1
  fi
}

# Waits up to <seconds> for every copy to end, then ends what is left.
wait_gone() {
  local s=${1:-120}
  for ((i = 0; i < s; i += 2)); do app_running || return 0; sleep 2; done
  echo "a copy of the app still runs after ${s}s: ending it"
  if [[ "${OS:-}" == Windows_NT ]]; then taskkill //F //IM numera-app.exe > /dev/null 2>&1; else pkill -f "$(app_pattern)"; fi
  sleep 2
}

# Serves the case's manifest, starts the installed copy with the self-test on, and checks its log.
run_case() {
  local c=$1 m=$1 log="$T/log-$1.jsonl"
  [[ $c == after ]] && m=good
  wait_gone 60
  cp "$T/latest-$m.json" "$T/srv/latest.json"
  rm -f "$log"
  local launch=()
  [[ "$(uname -s)" == Linux ]] && launch=(xvfb-run -a)
  echo "== $c"
  NUMERA_UPDATE_SELFTEST="$log" NUMERA_CONFIG_DIR="$T/cfg" timeout 300 "${launch[@]}" "$EXE" > "$T/app-$c.out" 2>&1 || true
  node .github/scripts/update-e2e.mjs check "$c" "$log" || { tail -40 "$T/app-$c.out"; return 1; }
}

# After the good case: the installer (Windows) or the swap (AppImage, macOS) has put 1.0.1 in
# place of the copy. On macOS and Linux the copy restarts itself with the self-test still set,
# finds nothing newer and ends by itself. On Windows the installer starts the new version
# without the self-test, as it would for a user, so that copy stays open: check that it runs
# and is 1.0.1, then end it.
wait_for_update() {
  if [[ "${OS:-}" == Windows_NT ]]; then
    local win v="" up=""
    win=$(cygpath -w "$EXE") # PowerShell cannot open Git Bash's /c/... paths
    for ((i = 0; i < 300; i += 3)); do
      v=$(powershell -NoProfile -Command "(Get-Item -LiteralPath '$win').VersionInfo.ProductVersion" 2>/dev/null | tr -d '\r')
      [[ $v == 1.0.1* ]] && break
      sleep 3
    done
    echo "installed version: ${v:-unknown}"
    [[ $v == 1.0.1* ]] || { echo "::error::the installed program is not 1.0.1 (${v:-unknown})"; return 1; }
    for ((i = 0; i < 60; i += 2)); do app_running && up=1 && break; sleep 2; done
    [[ -n $up ]] || { echo "::error::the installer did not start the new version"; return 1; }
    echo "the installer started the new version: ending it"
    taskkill //F //IM numera-app.exe > /dev/null 2>&1
    sleep 2
  fi
  wait_gone 120
}
