# Lines and blocks

A new line, further right, starts a block. A block belongs to the line above it: the body of a function, the cases of a
`match`. When something is only too long for one line, put brackets round all of it. Inside brackets, lines do not count.

```gaucho
import std.fold (Foldable, length)
import std.list (List(..))

names : List Text
names = (Cons "Ana"
  (Cons "Bruno"
  (Cons "Carla" Nil)))

main : Unit ->{Console} Unit
main = print (showNat (length names))
```

prints

```
3
```

Without the brackets, the second line starts a block of its own, and the list on the first line is not finished.
