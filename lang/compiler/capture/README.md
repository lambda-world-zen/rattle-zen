Run `lang/compiler/capture/check.sh` to compare the proposed rules with
`./lang/gaucho check`. Only a refusal containing the expected diagnostic counts.
The first line of each program states its expected outcome. The ordinary
pure program must always work. Add `--strict` to require every case.
No example runs or contacts a network. Check every declaration, including
unused functions, so an unreachable use cannot hide a leak.

These fixtures propose a single-host shorthand for the TACIT sketch.
`withNetwork host callback` gives the callback a fresh Network until it
returns. Grant authorizes opening that scope. The callback can also use
the caller's other abilities. Its result must be independent of the grant.
`status : Network -> Text ->{Network} Nat` stands for an HTTP status lookup.
A bare arrow permits no captures. Compare local with impure and closure.

For this proposal, Fork authorizes starting and joining children.
`fork` takes a Unit thunk and returns a fiber that retains the thunk's
captures. `join` waits for completion and yields the value on success.
The joined example discharges the child before leaving the scope.
These are proposed surface operations, distinct from the existing
`ioStart` and `ioJoin` operations on Io. A missing name or unsupported
arrow tells us nothing about whether a capability can escape.

Typed configuration is a second scoped grant. `withConfig name callback`
gives the callback a fresh Config until it returns, under Grant, and
`setting : Config -> Text ->{Config} Nat` reads one value from it. A value
read is plain data and may leave the scope (config, config-named); the
Config itself, a closure over it or an unjoined fiber holding it may not
(config-leak, config-closure, config-fiber), and a function that reads a
setting must give Config in its signature (config-undeclared).
