# Bootstrap copy of Formula/fleetperch.rb for the MohammadNaimDahee/homebrew-tap tap.
#
# Once Homebrew publishing is switched on in dist-workspace.toml, dist generates this
# file for every release and the `publish-homebrew-formula` job commits it to the tap.
# This copy is only for seeding the tap by hand (for example to offer v0.2.1 before the
# first automated release). It mirrors what dist 0.34 generates, so the first automated
# commit changes only the version and checksums.
#
# To refresh it for another release, replace every 0.2.1 and the four sha256 values
# with the lines from that release's sha256.sum:
#   gh release download vX.Y.Z -p sha256.sum -O -
class Fleetperch < Formula
  desc "FleetPerch: open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot."
  homepage "https://fleetperch.com"
  version "0.2.1"
  if OS.mac?
    if Hardware::CPU.arm?
      url "https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/v0.2.1/fleetperch-aarch64-apple-darwin.tar.xz"
      sha256 "57fbff0e68e0dc71c603ecc81f474575476fa3d36db9c71862292c87e832a48c"
    end
    if Hardware::CPU.intel?
      url "https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/v0.2.1/fleetperch-x86_64-apple-darwin.tar.xz"
      sha256 "69c238c8aee2840efa7972c93ca836caee47a8ef80c782f10889fafee63a76cf"
    end
  end
  if OS.linux?
    if Hardware::CPU.arm?
      url "https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/v0.2.1/fleetperch-aarch64-unknown-linux-gnu.tar.xz"
      sha256 "000d9a80e1da08f7afb3e53ac44a7403cef630e62c6cce98746cc7549b981f2a"
    end
    if Hardware::CPU.intel?
      url "https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/download/v0.2.1/fleetperch-x86_64-unknown-linux-gnu.tar.xz"
      sha256 "fea4aa03277778fe8440a8e0eca8c834eac253c749e80fb2eef8c2198a24cb98"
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
