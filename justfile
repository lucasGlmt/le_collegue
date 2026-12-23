# Construit l'image Docker, avec d'éventuelles options : just docker-build --platform linux/amd64
docker-build *options:
    docker build -t le-collegue {{options}} .
