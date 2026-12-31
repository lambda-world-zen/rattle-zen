# fusion.pl RUST_DIR GAUCHO_DIR: make the two sides' fusion lines comparable, in place, and count them.
# Slots made for a named continuation are numbered in the order each side meets them, so they are renumbered as they
# appear. Jumps are a set. A body the frozen compiler does not fuse, for want of a Rattle type to write, is dropped
# on both sides; whole: is Gaucho's own verdict and is only counted.
use strict; use warnings; use File::Find;
my ($rust, $gaucho) = @ARGV; my (%n, %whole);
sub lines { open my $f, '<:raw', $_[0] or die "$_[0]: $!\n"; local $/; my $t = <$f>; return split /\n/, defined $t ? $t : '', -1 }
sub named { return (split / = /, $_[0], 2)[0] } # what a line is about, before its first =
sub refused { return index($_[0], ' = not: ') >= 0 }
sub tidy {
  my ($line) = @_; my %seen;
  my $next = 0; $line =~ s/\b(eta[0-9]+#[0-9]+)/exists $seen{$1} ? $seen{$1} : ($seen{$1} = 'eta#' . $next++)/ge;
  my $at = rindex $line, ' jumps'; return $line if $at < 0;
  my ($head, $tail) = (substr($line, 0, $at), substr($line, $at + 6));
  return "$head jumps" . join '|', sort split /\|/, $tail, -1;
}
my @files; find({ no_chdir => 1, wanted => sub { push @files, substr($_, length($rust) + 1) if -f } }, $rust);
for my $name (sort @files) {
  my ($r, $g) = ("$rust/$name", "$gaucho/$name"); next unless -f $g;
  my @rust = lines($r); my %skip = map { named($_) => 1 } grep { /^fusion / && refused($_) } @rust;
  for my $side ([$r, 1, @rust], [$g, 0, lines($g)]) {
    my ($file, $frozen, @lines) = @$side; my (@rest, @fusion);
    for my $l (@lines) {
      if ($l =~ /^whole: /) { $whole{$l =~ /^whole: fused/ ? 'fused' : 'kept unfused'}++; next }
      if ($l !~ /^fusion /) { push @rest, $l; next }
      if ($skip{named($l)}) { $n{$frozen ? 'dropped' : refused($l) ? 'refused by both' : 'fused by Gaucho alone'}++; next }
      if ($frozen) { $n{compared}++; $n{'changed by fusion'}++ if $l =~ /@(ok|err|call):/; $n{'with jumps'}++ if substr($l, 1 + rindex $l, ' jumps') =~ /\|/ }
      push @fusion, refused($l) ? $l : tidy($l);
    }
    # Each side numbers what main reaches in its own order.
    open my $f, '>:raw', $file or die "$file: $!\n"; print $f join "\n", @rest, sort @fusion; close $f or die "$file: $!\n";
  }
}
print 'fusion: ', join(', ', map { "$_ $n{$_}" } sort keys %n), '; whole programs: ', join(', ', map { "$_ $whole{$_}" } sort keys %whole), "\n";
