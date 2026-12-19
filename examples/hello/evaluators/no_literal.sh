#!/bin/sh
# A script evaluator: add.py must add the numbers, not print a literal 3. (A stand-in for a slower check, such as a full test suite.)
if grep -Eq 'print\( *3 *\)' add.py; then
  printf '{"met": false, "rationale": "add.py prints a literal 3"}\n'
else
  printf '{"met": true, "rationale": "add.py does not print a literal 3"}\n'
fi
