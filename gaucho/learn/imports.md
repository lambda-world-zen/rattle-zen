# Several files

A file gives others only what its first line names, and takes from others only what it asks for by name. `std.list` is
the file `list.gh` of the library; `shapes` is `shapes.gh` beside your program, and `text.chars` is `text/chars.gh`.

```gaucho
import std.list (List(..), filter as keep)
import std.fold (length)

main : Unit ->{Console} Unit
main = print (showNat (length (keep (\x -> x < 3) [1, 2, 3])))
```

prints

```
2
```

`List(..)` brings a type with its constructors; `filter as keep` gives a name another one in this file. A file that
offers something begins with a line such as `export (area, Shape(..))`. Two files cannot import each other: what both
need goes into a third.
