# Names

A file sees what it declares itself, what the language always has, such as `print`, and what it imports by name. An
import says the file and the names: `std.fold` is the file `fold.gh` of the library.

```gaucho
import std.fold (Foldable, length)
import std.list (List(..), filter)

main : Unit ->{Console} Unit
main = print (showNat (length (filter (\x -> 1 < x) (Cons 1 (Cons 2 (Cons 3 Nil))))))
```

prints

```
2
```

`List(..)` brings the type and its constructors, `Cons` and `Nil`. Your own names may be the same as the library's: what
you declare is yours.
