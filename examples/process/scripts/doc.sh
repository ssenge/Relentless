#!/bin/sh
mkdir -p gates
echo "# $1 of $RLT_STEP_LABEL" > "gates/$1.md"
echo "{\"met\": true, \"rationale\": \"document $1 written\"}"
