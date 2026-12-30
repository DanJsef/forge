---
status: accepted
---

# Distribute releases as a Homebrew cask signed with our own certificate

Forge is going public, and nobody should have to build it from source to use it. A **release** is installed with `brew install --cask danjsef/tap/forge-app`, from a small public tap repository. The DMGs are on the releases page of Forge's own public repository. The cask installs the app and puts `forge` on PATH.

**Signing.** Releases are signed with a self-signed certificate we keep, not a paid Apple Developer ID. macOS therefore blocks the first launch and each user approves Forge once in System Settings. Homebrew carries that approval to an upgrade only when the signer is unchanged. An ad-hoc signature changes with every build, so it would ask again after every upgrade; one long-lived certificate should not. Losing the certificate means every user approves again. Moving to a Developer ID later keeps the install command.

**Two installations on one Mac.** The operator runs a **developer build** on their real tickets every day and also tests releases on the same Mac, so the two share nothing:

| | Release | Developer build |
|---|---|---|
| App | `/Applications/Forge.app` | `~/Applications/Forge Dev.app` |
| Identifier | `dev.danieljosef.forge` | `dev.danieljosef.forge.dev` |
| Data | `~/Library/Application Support/dev.danieljosef.forge` | `~/Library/Application Support/Forge` |

The developer build keeps the older folder because the operator's data is there, including managed worktrees that Git records by absolute path. It gives up the older identifier, `works.earendil.forge`, because Pi is published under that name and Forge's source is public. Only view preferences and Git section state belong to the identifier, and they start fresh once. The release has no users yet, so it takes a new folder and identifier.

**Upgrading while Forge is open.** Homebrew asks an app to quit, waits ten seconds and then replaces it regardless. A new CLI could then upgrade the database under the old desktop app. The cask asks Forge to quit and cancels the upgrade if it is still open.

Both behaviours were tried on 30 December 2026 with a throwaway app signed with this certificate, on macOS 27.0 with Homebrew 7.0.22 (FG-337). One approval covered the app and its CLI, and upgrades needed no new one. An app willing to quit was quit, upgraded and opened again. When the app refused to quit, the upgrade was cancelled after about ten seconds and the old app and CLI still worked; the same upgrade succeeded later with the app closed. Asking the app to quit is not enough, because Homebrew only warns when it stays open, so the cask also runs a check that fails the upgrade before anything is removed. Homebrew's source shows, untried, that an upgrade runs the check of the version already installed, so the first release has to get it right.

## Considered options

- **The cask in Forge's source repository.** One repository instead of two. But Homebrew finds a tap by its short name only when the repository is called `homebrew-*`, so installing would take a second command with the full address. Users would also download Forge's source and every later commit to `main`, and each release would add a cask commit there.
- **npm.** It suits command-line tools. It would need a script to place the app and would make Node a requirement for features that do not need it.
- **Prebuilt Homebrew formula.** Homebrew does not quarantine formulae, so there is no warning, but the app sits in Homebrew's own folder and Homebrew does not quit it before an upgrade. Kept as the fallback.
- **A cask that removes the quarantine attribute.** It would switch off a macOS safety check on other people's Macs without telling them.
- **Developer ID and notarization.** The smoothest install, at 99 USD a year. Deferred.
- **One installation per Mac.** Testing a release would replace the operator's daily app and could upgrade or lock out their real data.
