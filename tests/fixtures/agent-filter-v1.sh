#!/bin/sh
set -eu
case "$*" in
  capabilities) printf 'v=1\nresume\n' ;;
  *)
    test "$1:$2:$3:$4:$5:$6" = 'run:--version:1:--thread:fixture-thread:--turn'
    turn=$7
    shift 7
    test "$1:$2:$3:$4:$5:$6" = '--model:sonnet:--session:02fc3cf3-92a5-476f-ae09-405dfcc385ab:--effort:low'
    shift 6
    IFS= read -r prompt
    if IFS= read -r remainder; then exit 1; fi
    case "$turn:$#:${1-}:$prompt" in
      'fixture-first:0::first prompt') printf 'first answer' ;;
      'fixture-next:1:--resume:next prompt') printf 'next answer' ;;
      *) exit 1 ;;
    esac ;;
esac
