from typing import TYPE_CHECKING

from shop.discounts import apply_discount

if TYPE_CHECKING:
    from shop.cart import Cart


def total(items):
    return apply_discount(sum(i.price for i in items))


def _unused_rounding(x):
    return round(x, 2)
