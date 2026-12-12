# Bootstrap copy of Formula/fleetperch.rb for the MohammadNaimDahee/homebrew-tap tap.
#
# Once Homebrew publishing is switched on in dist-workspace.toml, dist generates this
# file for every release and the `publish-homebrew-formula` job commits it to the tap.
# This copy is only for seeding the tap by hand (for example to offer v0.3.0 before the
# first automated release). It mirrors what dist 0.34 generates, so the first automated
# commit changes only the version and checksums.
#
# To refresh it for another release, replace every 0.3.0 and the four sha256 values
# with the lines from that release's sha256.sum:
#   gh release download vX.Y.Z -p sha256.sum -O -
class Fleetperch < Formula
  desc "FleetPerch: open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot."
  homepage "https://mohammadnaimdahee.github.io/realtime-agent-monitor/"
  version "0.3.0"
  if OS.mac?
    if Hardware::CPU.arm?
      url "https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/v0.3.0/fleetperch-aarch64-apple-darwin.tar.xz"
      sha256 "b5db6193aa89c2bcd93782210977f050dbf31d442b146219b8aea493de0ed8c7"
    end
    if Hardware::CPU.intel?
      url "https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/v0.3.0/fleetperch-x86_64-apple-darwin.tar.xz"
      sha256 "d837811b34b7330dc7e0022cfcb8af13b0aca6b519ef534ceb0c5211fc72306c"
    end
  end
  if OS.linux?
    if Hardware::CPU.arm?
      url "https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/v0.3.0/fleetperch-aarch64-unknown-linux-gnu.tar.xz"
      sha256 "e9c98d234c6316cb792bef1ea24461b72436974f6764f39e25b790f046e5efd2"
    end
    if Hardware::CPU.intel?
      url "https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/v0.3.0/fleetperch-x86_64-unknown-linux-gnu.tar.xz"
      sha256 "a5aab4afaf85ea7d392440d28f16c6da8747111c12091eda72d0fda7c73b544a"
    end
  end
  license "MIT"

  BINARY_ALIASES = {
    "aarch64-apple-darwin":      {},
    "aarch64-unknown-linux-gnu": {},
    "x86_64-apple-darwin":       {},
    "x86_64-unknown-linux-gnu":  {},
  }.freeze

  def target_triple
    cpu = Hardware::CPU.arm? ? "aarch64" : "x86_64"
    os = OS.mac? ? "apple-darwin" : "unknown-linux-gnu"

    "#{cpu}-#{os}"
  end

  def install_binary_aliases!
    BINARY_ALIASES[target_triple.to_sym].each do |source, dests|
      dests.each do |dest|
        bin.install_symlink bin/source.to_s => dest
      end
    end
  end

  def install
    bin.install "fleetperch" if OS.mac? && Hardware::CPU.arm?
    bin.install "fleetperch" if OS.mac? && Hardware::CPU.intel?
    bin.install "fleetperch" if OS.linux? && Hardware::CPU.arm?
    bin.install "fleetperch" if OS.linux? && Hardware::CPU.intel?

    install_binary_aliases!

    # Homebrew will automatically install these, so we don't need to do that
    doc_files = Dir["README.*", "readme.*", "LICENSE", "LICENSE.*", "CHANGELOG.*"]
    leftover_contents = Dir["*"] - doc_files

    # Install any leftover files in pkgshare; these are probably config or
    # sample files.
    pkgshare.install(*leftover_contents) unless leftover_contents.empty?
  end
end
