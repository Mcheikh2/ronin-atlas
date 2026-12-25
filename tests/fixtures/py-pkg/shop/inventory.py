import logging


def register(fn):
    return fn


@register
def reserve(item):
    logging.info("reserved %s", item)
