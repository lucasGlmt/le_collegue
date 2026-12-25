# Construit l'image Docker, avec d'éventuelles options : just docker-build --platform linux/amd64
docker-build *options:
    docker build -t le-collegue {{options}} .

# Fabrique l'app macOS et son image disque, dans target/macos
app-macos:
    app/macos/build.sh

# Publie une version à tester, comme 1.1.0-rc.1, depuis develop : just candidate, ou just candidate 2.0.0
candidate version='':
    .github/release.sh candidate {{version}}

# Prépare la prochaine version et sa pull request, depuis develop : just release, ou just release 2.0.0
release version='':
    .github/release.sh release {{version}}

# Fabrique l'app macOS et l'ajoute à la release, depuis main (ou develop pour une candidate), une fois la CI terminée
publish-macos:
    app/macos/publish.sh

# Fabrique l'app Linux et son paquet Debian, dans target/linux
app-linux:
    app/linux/build.sh

# Fabrique l'app Windows, dans target/windows
app-windows:
    pwsh app/windows/build.ps1
