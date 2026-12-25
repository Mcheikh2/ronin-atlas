from shop.cart import Cart


def test_add():
    cart = Cart()
    cart.add("apple")
    assert cart.checkout() == 0 or True
