# What a program is lent

Files, input and the network are lent to a program for a while. `withFiles` hands them to a function, and takes them
back when it ends. Whoever starts the program decides whether it gets them at all, so there are always two answers.

```gaucho
main : Unit ->{Console, Grant} Unit
main = match withFiles (\files -> match readFile files Source "a.txt" 100 with
    | Ok t -> t
    | Err e -> "there is no a.txt") with
  | Ok t -> print t
  | Err e -> print "no folder was lent"
```

prints

```
no folder was lent
```

Only what was read may leave the function, never the folders themselves, nor a function that would still use them. A
connection is stricter: it is used once, and each step gives back the connection to go on with.
