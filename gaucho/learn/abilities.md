# What a function may do

A function that only works out an answer has a plain arrow, `->`. One that touches the world outside says so on its
arrow: `->{Console}` may print. Whoever calls it must be allowed the same, up to `main`. So the type of a function shows
what it can do, and one without anything on its arrow can do nothing but answer.

```gaucho
double : Nat -> Nat
double n = n + n

tell : Nat ->{Console} Unit
tell n = print ("twice " ++ showNat n ++ " is " ++ showNat (double n))

main : Unit ->{Console} Unit
main = tell 4
```

prints

```
twice 4 is 8
```
