class Bloodline < Formula
  desc "Background browser sessions for coding agents"
  homepage "https://github.com/charlespers/bloodline"
  version "@VERSION@"
  license "MIT"

  on_macos do
    on_arm do
      url "#{homepage}/releases/download/v#{version}/bloodline-#{version}-macos-arm64.tar.gz"
      sha256 "@MACOS_ARM64@"
    end
    on_intel do
      url "#{homepage}/releases/download/v#{version}/bloodline-#{version}-macos-x86_64.tar.gz"
      sha256 "@MACOS_X86_64@"
    end
  end

  depends_on :macos

  def install
    bin.install "bloodline"
  end

  test do
    assert_equal "bloodline #{version}", shell_output("#{bin}/bloodline --version").strip
  end
end
