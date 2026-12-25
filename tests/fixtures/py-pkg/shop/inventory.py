import logging


def register(fn):
    return fn


@register
def reserve(item):
    logging.info("reserved %s", item)


def audit():
    # Imported here, not at the top: cart imports this module, so a top-level import would loop.
    from shop.cart import Cart

    return Cart
