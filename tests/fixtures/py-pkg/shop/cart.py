import requests

from . import inventory
from .pricing import total


class Cart:
    def __init__(self):
        self.items = []

    def add(self, item):
        inventory.reserve(item)
        self.items.append(item)

    def checkout(self):
        if not self.items:
            return 0
        return total(self.items)


def fetch_prices(url):
    return requests.get(url).json()
