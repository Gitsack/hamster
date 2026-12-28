#!/bin/sh
# Overlap slow apt installs with compiling in a container job.
#   background.sh start <name> <command...>   run detached, output to /tmp/<name>.log
#   background.sh wait <name>                 print the log and return the command's status
set -eu
action=$1 name=$2
shift 2
case $action in
  start)
    rm -f "/tmp/$name.status"
    nohup sh -c '"$@"; echo $? > "$0.tmp"; mv "$0.tmp" "$0"' "/tmp/$name.status" "$@" > "/tmp/$name.log" 2>&1 &
    ;;
  wait)
    while [ ! -f "/tmp/$name.status" ]; do sleep 1; done
    cat "/tmp/$name.log"
    exit "$(cat "/tmp/$name.status")"
    ;;
esac
