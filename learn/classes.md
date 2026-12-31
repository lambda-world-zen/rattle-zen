# Classes and instances

A class names what can be done with many types. An instance says how one type does it. A function that asks for the
class works for every type that has an instance.

```gaucho
class Shown (a : Type)
  shown : a -> Text

data Colour = Red | Blue

instance Shown Colour
  shown c = match c with
    | Red -> "red"
    | Blue -> "blue"

instance Shown Nat
  shown n = "number " ++ showNat n

twice : Shown a => a -> Text
twice x = shown x ++ ", " ++ shown x

main : Unit ->{Console} Unit
main =
  print (twice Red)
  print (twice 3)
```

prints

```
red, red
number 3, number 3
```

There is one instance for a class and a type in the whole program, so a call always means the same. Some classes write
their instances themselves: a type that ends in `deriving Eq, Show` can be compared and written.
