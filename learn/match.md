# match

`match` looks at a value and has a line for each shape it can have. Every shape must be there: a forgotten case is found
while compiling and not when somebody meets it.

```gaucho
data Day = Weekday Nat | Saturday | Sunday

said : Day -> Text
said day = match day with
  | Weekday 5 -> "nearly there"
  | Weekday n -> showNat (6 - n) ++ " days to go"
  | Saturday | Sunday -> "free"

main : Unit ->{Console} Unit
main =
  print (said (Weekday 2))
  print (said Sunday)
```

prints

```
4 days to go
free
```

A case that takes everything else is written `| _ ->`. Use it when you mean it: with it, a day added later is not
pointed out to you.

A case may also say what it makes. In `data Term a = Number Nat : Term Nat | Yes Bool : Term Bool`, a `Number` is always
a `Term Nat`. A function that takes a `Term Nat` then has no line for `Yes`, since none can come, and a function
`Term a -> a` gives a number for the one and yes or no for the other. Such a function needs its signature.
