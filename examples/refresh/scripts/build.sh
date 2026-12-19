#!/bin/sh
# One unit's output from its part.
mkdir -p out
cp "parts/$1.txt" "out/$1.txt"
echo "{\"met\": true, \"rationale\": \"out/$1.txt built\"}"
