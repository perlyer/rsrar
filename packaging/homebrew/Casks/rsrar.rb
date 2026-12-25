cask "rsrar" do
  version "0.1.0"
  sha256 :no_check

  url "https://github.com/perlyer/rsrar/releases/download/v#{version}/rsrar_#{version}_universal.dmg"
  name "rsrar"
  desc "Cross-platform pure-Rust archive manager"
  homepage "https://github.com/perlyer/rsrar"

  app "rsrar.app"
  binary "#{appdir}/rsrar.app/Contents/MacOS/rsrar"
end
