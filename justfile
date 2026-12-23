# Construit l'image Docker, avec d'éventuelles options : just docker-build --platform linux/amd64
docker-build *options:
    docker build -t le-collegue {{options}} .

# Fabrique l'app macOS et son image disque, dans target/macos
app-macos:
    app/macos/build.sh

# Fabrique l'app macOS et l'ajoute à la release de la branche, une fois la CI terminée
publish-macos:
    app/macos/publish.sh

# Fabrique l'app Linux et son paquet Debian, dans target/linux
app-linux:
    app/linux/build.sh

# Fabrique l'app Windows, dans target/windows
app-windows:
    pwsh app/windows/build.ps1
