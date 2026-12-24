# Declared roots (Rat + Operator-Wort 2026-10-14; erweitert 2026-10-19).
# Sourced by the bin/ wrappers, never a build. Die Werkstatt haelt zwei Speicher:
# `sources/` (CDN-gebunden, rekonstruierbar) und `experiments/` (nur lokal).
# public ist der Release-Baum; das private Arbeits-Repo liegt ausserhalb und wird
# nur ueber OMEGAFLOW_WORK gesetzt. Alle Wurzeln werden hier einmal aufgeloest —
# kein Werkzeug erfindet einen Pfad.
if [ -n "${OMEGAFLOW_WORK:-}" ]; then
    : "${OMEGAFLOW_TMP:=$OMEGAFLOW_WORK/scratch}"
    : "${OMEGAFLOW_ZUSTAND:=$OMEGAFLOW_WORK/state}"
    : "${OMEGAFLOW_EXPERIMENTS:=$OMEGAFLOW_WORK/experiments}"
    : "${OMEGAFLOW_SOURCES:=$OMEGAFLOW_WORK/sources}"
    : "${OMEGAFLOW_CACHE:=$OMEGAFLOW_SOURCES}"
    : "${OMEGAFLOW_SPILL_DIR:=$OMEGAFLOW_WORK/research/tmp/archive_search/search}"
    export OMEGAFLOW_WORK OMEGAFLOW_ZUSTAND OMEGAFLOW_EXPERIMENTS OMEGAFLOW_SOURCES OMEGAFLOW_CACHE OMEGAFLOW_SPILL_DIR
else
    unset OMEGAFLOW_WORK OMEGAFLOW_ZUSTAND OMEGAFLOW_EXPERIMENTS OMEGAFLOW_SOURCES OMEGAFLOW_CACHE OMEGAFLOW_SPILL_DIR
    : "${OMEGAFLOW_TMP:=${TMPDIR:-/tmp}}"
fi
: "${OMEGAFLOW_PRIVATE:=$HOME/projects/omegaflow-private}"
export OMEGAFLOW_TMP OMEGAFLOW_PRIVATE
