# OpenLogi Homebrew Installation

OpenLogi is available through Homebrew for macOS.

## Official Homebrew Cask (Recommended)

OpenLogi ships in the official [Homebrew Cask](https://github.com/Homebrew/homebrew-cask) repository:

```bash
brew install --cask openlogi
```

This is the recommended installation method. The cask is automatically updated when new versions are released.

## AprilNEA's Tap (Bleeding Edge)

For users who want to track the latest GitHub release (including beta and prerelease builds), AprilNEA maintains a personal tap:

```bash
# Add the tap
brew tap AprilNEA/tap

# Install OpenLogi
brew install --cask AprilNEA/tap/openlogi@latest
```

**Note**: This cask conflicts with the official `openlogi` cask. You can only have one installed at a time.

### When to Use the Tap

- You want beta or prerelease builds
- You want the absolute latest release as soon as it's published
- You're testing new features before they reach the official cask

### When to Use the Official Cask

- You want stable releases only
- You prefer the official Homebrew distribution channel
- You don't need bleeding-edge features

## Updates

Both installation methods support automatic updates:

```bash
# Update OpenLogi (official cask)
brew upgrade --cask openlogi

# Update OpenLogi (AprilNEA tap)
brew upgrade --cask AprilNEA/tap/openlogi@latest
```

## Uninstall

```bash
# Remove OpenLogi (official cask)
brew uninstall --cask openlogi

# Remove OpenLogi (AprilNEA tap)
brew uninstall --cask AprilNEA/tap/openlogi@latest

# Remove all configuration and cache files
brew cleanup --prune=all
```

## System Requirements

- macOS 13 (Ventura) or later
- Apple Silicon (M1/M2/M3/M4) or Intel x86_64

## Migration

If you previously installed `AprilNEA/tap/openlogi` (without `@latest`), Homebrew will automatically migrate you to the official cask on the next `brew update`. This happens via `tap_migrations.json` in the tap repository.

## Troubleshooting

### Cask Already Installed

If you see "Error: Cask 'openlogi' is already installed", you likely have the official cask installed. To switch to the tap version:

```bash
brew uninstall --cask openlogi
brew install --cask AprilNEA/tap/openlogi@latest
```

### SHA256 Mismatch

If you get a SHA256 mismatch error after a new release:

```bash
brew update
brew upgrade --cask openlogi  # or AprilNEA/tap/openlogi@latest
```

## Links

- [OpenLogi Repository](https://github.com/AprilNEA/OpenLogi)
- [Official Homebrew Cask](https://github.com/Homebrew/homebrew-cask/blob/master/Casks/o/openlogi.rb)
- [AprilNEA's Tap](https://github.com/AprilNEA/homebrew-tap)
- [Homebrew Website](https://brew.sh)