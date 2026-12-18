#!/usr/bin/env bash
# Compacta o código em backup/stats-<versão>.build.<NN>.tar.gz
#   <versão> = MAJOR.MINOR lido de VERSION em stats_overlay.py (ex.: 1.0)
#   <NN>     = número do build, sequencial dentro da mesma versão (01, 02, …)
# Para restaurar: tar -xzf stats-1.0.build.01.tar.gz  (extrai a pasta stats-source/)
set -euo pipefail

SRC="$(cd "$(dirname "$0")" && pwd)"
BACKUP_DIR="/home/israelborges/Documentos/Projetos/stats/backup"

full=$(sed -n 's/^VERSION = "\([0-9.]*\)".*/\1/p' "$SRC/stats_overlay.py")
version=$(echo "$full" | cut -d. -f1,2)
[[ -n "$version" ]] || { echo "VERSION não encontrada em stats_overlay.py" >&2; exit 1; }

mkdir -p "$BACKUP_DIR"
last=0
shopt -s nullglob
for f in "$BACKUP_DIR"/stats-"$version".build.*.tar.gz; do
    n=${f##*.build.}; n=${n%.tar.gz}
    (( 10#$n > last )) && last=$((10#$n))
done
build=$(printf "%02d" $((last + 1)))

out="$BACKUP_DIR/stats-$version.build.$build.tar.gz"
tar -czf "$out" --exclude=__pycache__ \
    -C "$(dirname "$SRC")" "$(basename "$SRC")"
echo "Backup salvo em $out"
