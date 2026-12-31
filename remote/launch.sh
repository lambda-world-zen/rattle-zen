#!/bin/bash
# launch BUILDER FOLDER PEER ARGUMENT...   (absolute paths; the peer's keys on standard input, kept off the disk)
# A receiver's outer layer: starts PEER with an empty environment and does the jobs it asks for on its standard output,
# by BUILDER in FOLDER, answering on its standard input; the messages are described in gaucho/remote/build.gh. Each job
# has an empty environment, no input, no other open file, a deadline and bounded output, and all it started is killed
# when it is over. The peer cannot name a program: a job is one of the builder's five verbs. Ends with the peer's code.
# The two are joined by plain pipes: on macOS a poll on a named pipe never wakes for a write of 64 KB or more.
export LC_ALL=C PATH=/usr/bin:/bin:/usr/sbin:/sbin
[[ $# -ge 3 && $1 == /* && $2 == /* && $3 == /* ]] || { echo "usage: launch /BUILDER /FOLDER /PEER [ARGUMENT]..." >&2; exit 64; }
exec perl -e '
use strict; use Time::HiRes qw(time sleep); use POSIX ":sys_wait_h";
my ($builder, $folder, @peer) = @ARGV; my ($peer, $job); chdir $folder or die "$folder: $!\n";
sub started { my ($in, $out, $err, $group, @run) = @_; my $pid = fork; defined $pid or die "fork: $!\n"; if ($pid) { setpgrp($pid, $pid) if $group; return $pid }
  setpgrp(0, 0) if $group; $SIG{$_} = "DEFAULT" for qw(PIPE TERM INT HUP ALRM);
  open STDIN, $in ? "<&" : "<", $in || "/dev/null"; open STDOUT, ">&", $out; open STDERR, ">", "/dev/null" unless $err;
  %ENV = (); exec { $run[0] } @run; POSIX::_exit(127) }
sub stopped { kill "KILL", -$job if $job; kill "KILL", $peer if $peer; exit 143 }
$SIG{$_} = \&stopped for qw(TERM INT HUP ALRM); $SIG{PIPE} = "IGNORE";
my $keys = ""; while (sysread(STDIN, $keys, 65536, length $keys)) {}
pipe(my $asked, my $asks) && pipe(my $hears, my $told) or die "pipe: $!\n";
$peer = started($hears, $asks, 1, 0, @peer); close $asks; close $hears;
sub tell_peer { my $all = shift; while (length $all) { my $n = syswrite $told, $all; return unless $n; substr($all, 0, $n) = "" } }
tell_peer(sprintf("b%08d", 2 * length $keys) . unpack("H*", $keys)); $keys = "";
my $have = ""; sub more { sysread($asked, $have, 65536, length $have) }
sub done { my ($verb, $ms, $most, @fields) = @_; return (902, "") if $verb !~ /^(kept|pieces|hold|verify|build|run|summary)$/ || grep { /\0/ } @fields;
  my $end = time + $ms / 1000; pipe(my $r, my $w) or return (902, ""); my ($out, $how, $over) = ("", undef, 0);
  $job = started(undef, $w, 0, 1, $builder, $verb, @fields); close $w;
  while (!defined $how) { my $left = $end - time; if ($left <= 0) { $how = 900; last }
    my $see = ""; vec($see, fileno $r, 1) = 1; next unless select($see, undef, undef, $left) > 0;
    last unless sysread($r, $out, 65536, length $out); $how = 901 if length $out > $most }
  until (defined $how || $over) { $over = waitpid($job, WNOHANG); if (!$over) { if (time >= $end) { $how = 900 } else { sleep 0.002 } } }
  my $status = $?; kill "KILL", -$job; waitpid($job, 0) unless $over; undef $job;
  $how //= $status & 127 ? 902 : $status >> 8; return ($how, $how > 255 ? "" : $out) }
$| = 1; my $lines = 0;
while (1) {
  if ($lines) { print $have; $have = ""; more() or last; next }       # after `said`, what is printed is only shown
  my $n = index($have, "\n"); if ($n < 0) { more() or last; next }
  my $line = substr($have, 0, $n + 1, "");
  if ($line eq "said\n") { $lines = 1 }
  elsif ($line =~ /^job (\w+) (\d+) (\d+)((?: \d+)*)$/) { my ($verb, $ms, $most) = ($1, $2, $3); my @sizes = split " ", $4;
    my $want = 1; $want += $_ for @sizes; while (length $have < $want) { more() or stopped() }   # print ends with a newline
    my @fields = map { substr($have, 0, $_, "") } @sizes; substr($have, 0, 1) = "";
    my ($how, $out) = done($verb, $ms, $most, @fields); tell_peer(sprintf("%03d%09d", $how, length $out) . $out) }
  else { print $line } }
print $have; close $told; waitpid($peer, 0); exit($? & 127 ? 128 + ($? & 127) : $? >> 8);
' "$@"
