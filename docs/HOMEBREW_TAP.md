# Homebrew Tap Setup Complete

## Summary

OpenLogi is now fully available through Homebrew for macOS users. The infrastructure is already in place and working.

## What's Available

### 1. Official Homebrew Cask (Recommended)

OpenLogi ships in the official [Homebrew Cask](https://github.com/Homebrew/homebrew-cask) repository:

```bash
brew install --cask openlogi
```

**Status**: ✅ Already available in official Homebrew

### 2. AprilNEA's Personal Tap (Bleeding Edge)

For users who want beta/prerelease builds or the absolute latest release:

```bash
# Add the tap
brew tap AprilNEA/tap

# Install OpenLogi
brew install --cask AprilNEA/tap/openlogi@latest
```

**Status**: ✅ Already available at [AprilNEA/homebrew-tap](https://github.com/AprilNEA/homebrew-tap)

## Current Tap Contents

The `AprilNEA/homebrew-tap` repository contains:

- **Casks/**
  - `openlogi@latest.rb` — Tracks latest GitHub releases
  - `byokey.rb` — BYOKEY menu-bar app (discontinued)
  - `coteditor-surge.rb` — CotEditor syntax/scripts

- **Formula/**
  - `byokey.rb` — BYOKEY CLI proxy gateway

- **Documentation**
  - `README.md` — Package list and installation instructions
  - `tap_migrations.json` — Automatic migration from old tap names

## Automatic Updates

The release workflow (`.github/workflows/release.yml`) automatically dispatches updates to the tap:

1. **Stable releases** trigger `update-openlogi` event
2. **Beta releases** trigger `update-openlogi-beta` event
3. The tap repository receives the dispatch and updates the cask automatically

This is handled by the `homebrew-tap` job in the release workflow (lines 538-579).

## User Documentation

Created `docs/INSTALLATION.md` with:
- Installation instructions for both methods
- When to use each method
- Update and uninstall instructions
- System requirements
- Troubleshooting guide
- Migration information

The main `README.md` already includes Homebrew installation in the Install section (lines 193-197).

## Cask Details

The `openlogi@latest` cask:

```ruby
cask "openlogi@latest" do
  arch arm: "arm64", intel: "x86_64"

  version "0.9.0"
  sha256 arm:   "308b676d94be48c8a55f4953cd81699945d0d8740da06881d986a9f289837012",
         intel: "49b5e36e1d3c6887f2b9568646714fc5a64d99adf4ae370e734ad6880eb3ec19"

  url "https://github.com/AprilNEA/OpenLogi/releases/download/v#{version}/OpenLogi-v#{version}-macos-#{arch}.dmg"
  name "OpenLogi"
  desc "Lightweight, local-first companion for Logitech HID++ peripherals"
  homepage "https://github.com/AprilNEA/OpenLogi"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true
  conflicts_with cask: "openlogi"
  depends_on macos: :ventura

  app "OpenLogi.app"

  zap trash: [
    "~/.config/openlogi",
    "~/.local/share/openlogi",
    "~/Library/Caches/org.openlogi.openlogi",
    "~/Library/Preferences/org.openlogi.openlogi.plist",
    "~/Library/Saved Application State/org.openlogi.openlogi.savedState",
  ]
end
```

**Features**:
- Universal binary support (Apple Silicon + Intel)
- Automatic updates via `auto_updates true`
- Conflicts with official cask to prevent duplicate installs
- Complete cleanup on uninstall via `zap` directive
- Livecheck for automatic version detection

## Migration Path

Users who had `AprilNEA/tap/openlogi` (without `@latest`) are automatically migrated to the official cask via `tap_migrations.json`:

```json
{
  "openlogi": "openlogi"
}
```

This happens automatically on the next `brew update`.

## Testing the Installation

To test the tap locally:

```bash
# Tap the repository
brew tap AprilNEA/tap

# Install
brew install --cask AprilNEA/tap/openlogi@latest

# Verify
brew list --cask | grep openlogi

# Update
brew upgrade --cask AprilNEA/tap/openlogi@latest

# Uninstall
brew uninstall --cask AprilNEA/tap/openlogi@latest
```

## Next Steps for Users

1. **For stable users**: `brew install --cask openlogi`
2. **For beta users**: `brew tap AprilNEA/tap && brew install --cask AprilNEA/tap/openlogi@latest`
3. **For source builds**: See `docs/DEVELOPMENT.md`

## Maintenance

The tap is automatically maintained by the release workflow. No manual intervention is needed for:
- Version updates
- Checksum updates
- Release notifications

Manual updates are only needed if:
- The cask structure changes significantly
- New dependencies are added
- The uninstall/cleanup paths change

## Links

- **Official Cask**: https://github.com/Homebrew/homebrew-cask/blob/master/Casks/o/openlogi.rb
- **Personal Tap**: https://github.com/AprilNEA/homebrew-tap
- **Tap Cask**: https://github.com/AprilNEA/homebrew-tap/blob/master/Casks/openlogi@latest.rb
- **Installation Guide**: `docs/INSTALLATION.md`