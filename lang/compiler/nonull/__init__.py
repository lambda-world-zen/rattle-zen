"""Closed Option constructors and total elimination for the bootstrap frontend."""
import ast

SCALARS = {'Nat': 'usize', 'Text': '&str'}
RESERVED = {'null', 'Null', 'NULL', 'nil', 'None', 'Some', 'Nothing', 'fold', *SCALARS}


def binding(name, fail):
    if name in RESERVED:
        fail(f'{name} is reserved, choose a binding name')


def option(node, expr, names, fail):
    if not isinstance(node.func, ast.Name) or node.keywords:
        fail('expected Some(value), Nothing(type) or fold(option, empty, lambda x: present)')
    op = node.func.id
    args = node.args
    if op == 'Some' and len(args) == 1:
        ty, value = expr(args[0])
        return ('Option', ty), f'Some({value})'
    if op == 'Nothing' and len(args) == 1:
        ty = args[0].id if isinstance(args[0], ast.Name) else ''
        if ty not in SCALARS:
            fail('Nothing needs an explicit Nat or Text payload type')
        return ('Option', ty), '{ let absent: Option<' + SCALARS[ty] + '> = None; absent }'
    if op != 'fold' or len(args) != 3 or not isinstance(args[2], ast.Lambda):
        fail('use Some(value), Nothing(type) or fold(option, empty, lambda x: present)')
    ty, value = expr(args[0])
    if not isinstance(ty, tuple) or ty[0] != 'Option':
        fail('fold requires an Option')
    empty_ty, empty = expr(args[1])
    params = args[2].args
    if (len(params.args) != 1 or params.posonlyargs or params.kwonlyargs or
            params.vararg or params.kwarg or params.defaults):
        fail('present branch needs exactly one payload binding')
    name = params.args[0].arg
    binding(name, fail)
    if name in names:
        fail('payload binding would shadow ' + name)
    local = 'payload' + str(len(names))
    names[name] = ty[1], local
    try:
        present_ty, present = expr(args[2].body)
    finally:
        del names[name]
    if present_ty != empty_ty:
        fail('both fold branches must return the same type')
    return empty_ty, f'(match {value} {{ None => {empty}, Some({local}) => {present}, }})'
