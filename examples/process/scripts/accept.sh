#!/bin/sh
# accepts the item; the gate after the loop asks about the document this builds up (no `prepare` of its own)
echo "$1" >> accepted.log
mkdir -p gates
echo "$1 since $2" >> gates/build.md
echo "{\"met\": true, \"rationale\": \"accepted $1 ($RLT_STEP)\"}"
