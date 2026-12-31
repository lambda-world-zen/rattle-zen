# Using: a value handed on by itself

Some values go through many functions before one of them needs them, such as the language of a request. A signature that
says `Using lang Language` asks for one, and the functions between hand it on without a word.

```gaucho
data Language = Spanish | English

formatDate : Using lang Language => Nat -> Text
formatDate day = match lang with
  | Spanish -> showNat day ++ " de diciembre"
  | English -> "December " ++ showNat day

heading : Using lang Language => Nat -> Text
heading day = formatDate day

request : Using lang Language => Nat -> Text
request day = heading day

main : Unit ->{Console} Unit
main =
  let spanish = Spanish
  let english = English
  print (request 31 (using spanish))
  print (request 31 (using english))
```

prints

```
31 de diciembre
December 31
```

- **Whoever starts says it once,** at the call: `request 31 (using spanish)`.
- **Every function on the way says in its signature that it needs one.** Nothing is looked up while the program runs: it is
  a parameter like any other.
- **Two values of one type at hand:** the compiler does not choose. Say which with `(using lang)`.
- It works between the functions of one file.
