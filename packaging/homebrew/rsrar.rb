class Rsrar < Formula
  desc "Fast, pure-Rust, zero-trust cross-platform archive manager"
  homepage "https://github.com/perlyer/rsrar"
  version "0.1.4"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/perlyer/rsrar/releases/download/v#{version}/rsrar-cli-aarch64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_SHA256"
    end
    on_intel do
      url "https://github.com/perlyer/rsrar/releases/download/v#{version}/rsrar-cli-x86_64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_SHA256"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/perlyer/rsrar/releases/download/v#{version}/rsrar-cli-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "REPLACE_WITH_SHA256"
    end
    on_intel do
      url "https://github.com/perlyer/rsrar/releases/download/v#{version}/rsrar-cli-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "REPLACE_WITH_SHA256"
    end
  end

  def install
    bin.install "rsrar"
    bin.install "rsrar-worker"
    bin.install_symlink "rsrar" => "rr"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/rsrar --version")
  end
end
