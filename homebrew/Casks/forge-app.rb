# Written by the publish command in Forge's repository. Changes made in the tap are overwritten.
cask "forge-app" do
  version "0.0.0"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/DanJsef/forge/releases/download/v#{version}/Forge_#{version}_aarch64.dmg"
  name "Forge"
  desc "Local-first project manager that runs coding agents on your tickets"
  homepage "https://github.com/DanJsef/forge"

  depends_on arch: :arm64
  depends_on macos: :golden_gate

  app "Forge.app"
  binary "#{appdir}/Forge.app/Contents/MacOS/forge"

  # Homebrew only warns when an app does not quit, then replaces it. The script runs after the quit
  # attempt and before anything is removed, so failing there leaves the installed version untouched.
  # `-a` also finds a Forge whose own agent runs brew; `[f]` keeps the script from finding itself.
  uninstall quit:   "dev.danieljosef.forge",
            script: {
              executable: "/bin/sh",
              args:       ["-c", <<~SH],
                if /usr/bin/pgrep -aqf "/Forge.app/Contents/MacOS/[f]orge-desktop"; then
                  echo "Forge is still open. Quit it, then run this again." >&2
                  exit 1
                fi
              SH
            }

  # No zap stanza: it would be the place to delete user data, and tickets are never deleted.

  caveats <<~EOS
    Foundry also installs a `forge` command. If you have both, your PATH decides
    which one runs in a terminal; `which forge` shows it. If Foundry came from
    Homebrew, run `brew unlink foundry` before installing Forge.

    Uninstalling keeps your tickets, also with --zap. They are in
      ~/Library/Application Support/dev.danieljosef.forge
  EOS
end
