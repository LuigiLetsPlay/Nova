#!/bin/sh
# Kopiert die Brillen-Seite ins Veröffentlichungs-Repo und gibt ihr eine neue Fassungsnummer.
# Aufruf: brille-web/veroeffentlichen.sh /pfad/zu/nova-brille   (danach dort committen und pushen)
set -eu
von=$(cd "$(dirname "$0")" && pwd)
ziel=$1
for f in index.html nova.css manifest.webmanifest nova.js krypto.js aufnahme.js freihand.js leitung.js direkt.js handy.js wetter.js schnell.js sw.js; do cp "$von/$f" "$ziel/$f"; done
cp "$von"/*.png "$ziel/"
mkdir -p "$ziel/widgets" && cp "$von"/widgets/* "$ziel/widgets/"
nr=$(cd "$ziel" && cat index.html nova.css *.js | sha256sum | cut -c1-12)
sed -i "s/^const FASSUNG = .*/const FASSUNG = \"$nr\";/" "$ziel/sw.js" "$ziel/nova.js"
echo "Fassung $nr"
