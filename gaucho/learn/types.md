# Types

Every value has a type: `3` is a Nat, `"three"` is a Text. A function says what it takes and what it gives. When a value
of one type stands where another is wanted, the program is refused, before it runs.

```gaucho
greeting : Text -> Nat -> Text
greeting name visits = name ++ ", visit number " ++ showNat visits

main : Unit ->{Console} Unit
main = print (greeting "Ana" 3)
```

prints

```
Ana, visit number 3
```

`++` joins two texts, so the number goes through `showNat` first. `greeting 3 "Ana"` is refused: two types meet and do
not fit, Text and Nat. The compiler names both, because it cannot know which of the two you meant.
