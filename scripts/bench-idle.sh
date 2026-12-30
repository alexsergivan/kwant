#!/bin/bash
# kwnt idle-footprint benchmark. Usage: ./bench-idle.sh /path/to/kwnt   (needs curl; Linux)
BIN=${1:-./kwnt}
PORT=18799
# curl exits 7 only when nothing listens there; another server would answer the health check and give false numbers.
curl -s -m 2 -o /dev/null http://127.0.0.1:$PORT/
[ $? -eq 7 ] || { echo "port $PORT is already in use, stop what runs there first" >&2; exit 1; }
for run in 1 2 3 4 5; do
  D=$(mktemp -d)
  export DO_NOT_TRACK=1
  s=$(date +%s%N)
  $BIN --data-dir $D serve --host 127.0.0.1 --port $PORT --no-laya > $D/run.log 2>&1 &
  PID=$!
  for i in $(seq 1 600); do
    code=$(curl -s -o /dev/null -w "%{http_code}" http://127.0.0.1:$PORT/api/health)
    [ "$code" = "200" ] && break
    sleep 0.01
  done
  e=$(date +%s%N)
  if [ "$code" != "200" ] || ! kill -0 $PID 2>/dev/null; then
    echo "kwnt did not start:" >&2; tail -5 $D/run.log >&2
    kill $PID 2>/dev/null; wait $PID 2>/dev/null; rm -rf $D; exit 1
  fi
  ms=$(( (e - s) / 1000000 ))
  sleep 5
  rss=$(awk '/VmRSS/{printf "%.1f", $2/1024}' /proc/$PID/status)
  thr=$(awk '/Threads/{print $2}' /proc/$PID/status)
  t1=$(awk '{print $14+$15}' /proc/$PID/stat); sleep 10; t2=$(awk '{print $14+$15}' /proc/$PID/stat)
  for i in $(seq 1 200); do curl -s -o /dev/null http://127.0.0.1:$PORT/; curl -s -o /dev/null http://127.0.0.1:$PORT/api/health; done
  rss2=$(awk '/VmRSS/{printf "%.1f", $2/1024}' /proc/$PID/status)
  dsk=$(du -sk $D | cut -f1)
  echo "run=$run cold_start_ms=$ms http=$code idle_rss_mb=$rss threads=$thr idle_cpu_ticks_10s=$((t2-t1)) rss_after_400_req_mb=$rss2 fresh_data_kb=$dsk"
  kill $PID; wait $PID 2>/dev/null; rm -rf $D
done
