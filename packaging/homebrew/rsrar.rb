class Rsrar < Formula
  desc "Fast, pure-Rust, zero-trust cross-platform archive manager"
  homepage "https://github.com/perlyer/rsrar"
  version "0.1.0"
  license any_of: ["MIT", "Apache-2.0"]

  def install
    bin.install "rsrar"
    bin.install "rsrar-worker"
    bin.install_symlink "rsrar" => "rr"
  end
end
