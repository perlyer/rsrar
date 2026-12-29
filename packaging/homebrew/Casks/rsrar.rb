cask "rsrar" do
  arch arm: "aarch64", intel: "x64"

  version "0.1.4"
  sha256 :no_check

  url "https://github.com/perlyer/rsrar/releases/download/v#{version}/rsrar_#{version}_#{arch}.dmg"
  name "rsrar"
  desc "Cross-platform pure-Rust archive manager"
  homepage "https://github.com/perlyer/rsrar"

  app "rsrar.app"
  binary "#{appdir}/rsrar.app/Contents/MacOS/rsrar"
end
