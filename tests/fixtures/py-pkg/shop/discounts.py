from shop import pricing


def apply_discount(amount):
    if amount > 100 and pricing is not None:
        return amount * 0.9
    return amount


def legacy_discount(amount):
    return amount
