#!/usr/bin/env python3
"""Write the demo project the website's pictures show: a made-up web shop.

    python3 make_suite.py DIR

About 150 tests in 13 suites that only log and sleep, so a full run takes
40 seconds. Six tests fail on their first attempt and pass when they are rerun
(a marker file in DIR/.state remembers the attempt), and one always fails.
"""
from pathlib import Path
import random
import shutil
import sys

# suite file: (documentation, tags, keyword, [(name template, [variants])])
SUITES = {
    "api/Catalogue.robot": ("The product catalogue service", "api", "Call Service", [
        ("Product Page Returns {}", ["Price", "Stock Level", "Images", "Variants", "Related Items"]),
        ("Search Finds Products By {}", ["Name", "Brand", "Barcode", "Category", "Partial Word"]),
        ("Category Listing Sorts By {}", ["Price", "Popularity", "Newest", "Rating"]),
    ]),
    "api/Customers.robot": ("Customer accounts and their data", "api", "Call Service", [
        ("Customer Can Update {}", ["Email", "Phone Number", "Delivery Address", "Password", "Language"]),
        ("Registration Rejects {}", ["Duplicate Email", "Weak Password", "Missing Name", "Invalid Country"]),
        ("Data Export Contains {}", ["Orders", "Addresses", "Consents"]),
    ]),
    "api/Orders.robot": ("Creating, changing and cancelling orders", "api", "Call Service", [
        ("Create Order With {}", ["One Item", "Many Items", "A Voucher", "A Gift Note", "Split Delivery", "Express Delivery"]),
        ("Cancel Order {}", ["Before Payment", "After Payment", "After Dispatch"]),
        ("Order Status Moves To {}", ["Paid", "Packed", "Shipped", "Delivered", "Returned"]),
        ("Order Total Includes {}", ["Tax", "Shipping", "Discount", "Rounding"]),
    ]),
    "api/Payments.robot": ("Payment providers and refunds", "api    payments", "Call Service", [
        ("Pay With {}", ["Credit Card", "Debit Card", "Bank Transfer", "Gift Card", "Wallet"]),
        ("Payment Is Declined For {}", ["Expired Card", "Insufficient Funds", "Wrong Security Code", "Blocked Country"]),
        ("Refund {}", ["Full Order", "Single Item", "Shipping Only", "Twice Is Refused"]),
    ]),
    "api/Webhooks.robot": ("Events sent to other systems", "api", "Call Service", [
        ("Webhook Is Sent When {}", ["Order Is Created", "Order Is Paid", "Order Is Shipped", "Stock Runs Low", "Refund Completes"]),
        ("Webhook Retries After {}", ["Timeout", "Server Error", "Connection Reset"]),
    ]),
    "devices/Barcode_Scanner.robot": ("The hand scanner in the warehouse", "device", "Talk To Device", [
        ("Scanner Reads {}", ["EAN 13", "Code 128", "QR Code", "Damaged Label", "Label In Low Light"]),
        ("Scanner Reconnects After {}", ["Power Loss", "Network Loss", "Firmware Update"]),
    ]),
    "devices/Pickup_Locker.robot": ("The parcel locker outside the shop", "device", "Talk To Device", [
        ("Locker Door Opens With {}", ["Pickup Code", "Courier Badge", "Master Key"]),
        ("Locker Reports {}", ["Door Left Open", "Full Compartments", "Low Temperature", "Power Failure"]),
        ("Locker Display Shows {}", ["Welcome Screen", "Pickup Code Prompt", "Out Of Order"]),
    ]),
    "devices/Receipt_Printer.robot": ("The printer at the counter", "device", "Talk To Device", [
        ("Receipt Shows {}", ["Shop Name", "Tax Lines", "Loyalty Points", "Return Policy"]),
        ("Printer Warns About {}", ["Paper Low", "Paper Jam", "Open Cover", "Overheating"]),
    ]),
    "web/Account.robot": ("Signing in and managing an account", "web", "Drive Browser", [
        ("Sign In With {}", ["Email", "Phone Number", "Passkey", "One Time Code"]),
        ("Account Page Shows {}", ["Recent Orders", "Saved Cards", "Loyalty Points", "Open Returns"]),
        ("Sign In Is Refused With {}", ["Wrong Password", "Locked Account", "Expired Link"]),
    ]),
    "web/Cart.robot": ("The shopping cart", "web", "Drive Browser", [
        ("Cart Keeps Items After {}", ["Reload", "Sign In", "Language Change", "A Day"]),
        ("Cart Updates When {}", ["Quantity Changes", "Item Is Removed", "Price Changes", "Stock Runs Out"]),
        ("Voucher Is {}", ["Applied", "Refused When Expired", "Refused Twice", "Removed"]),
    ]),
    "web/Checkout.robot": ("From cart to confirmation", "web", "Drive Browser", [
        ("Checkout As {}", ["Guest", "Returning Customer", "Business Customer"]),
        ("Checkout Validates {}", ["Postal Code", "Phone Number", "Card Number", "Company Number", "Empty Fields"]),
        ("Delivery Option {} Is Offered", ["Standard", "Express", "Pickup Locker", "Evening"]),
        ("Confirmation Shows {}", ["Order Number", "Delivery Date", "Invoice Link"]),
    ]),
    "web/Search.robot": ("Finding products", "web", "Drive Browser", [
        ("Search Suggests {}", ["Products", "Categories", "Brands", "Recent Searches"]),
        ("Filter Results By {}", ["Price", "Color", "Size", "Rating", "Availability"]),
        ("Empty Search Offers {}", ["Popular Products", "Spelling Help"]),
    ]),
    "web/Accessibility.robot": ("Keyboard and screen reader use", "web", "Drive Browser", [
        ("{} Works With Keyboard Only", ["Menu", "Search", "Cart", "Checkout", "Sign In"]),
        ("{} Has Readable Contrast", ["Home Page", "Product Page", "Checkout Page"]),
        ("{} Announces Changes", ["Cart Counter", "Form Errors", "Search Results"]),
    ]),
}
FLAKY = {
    "Webhook Retries After Timeout": "Expected 3 delivery attempts but the receiver counted 2",
    "Pay With Bank Transfer": "Provider answered 504 Gateway Timeout after 30 s",
    "Scanner Reads Label In Low Light": "No scan received within 5 s",
    "Checkout Validates Postal Code": "Element 'postal-code-error' was not visible after 10 s",
    "Cart Updates When Price Changes": "Cart total was 41.90 but should have been 39.90",
    "Search Suggests Recent Searches": "Suggestion list was empty",
}
BROKEN = {"Locker Reports Low Temperature": "Alarm 'low-temperature' was raised at 4 °C, expected at 2 °C"}
SKIPPED = {
    "Sign In With Passkey": "The test browser has no passkey device",
    "Order Total Includes Rounding": "Waiting for the new tax rules",
    "Scanner Reconnects After Firmware Update": "No firmware image in this build",
}
RESOURCE = """*** Settings ***
Library    OperatingSystem

*** Variables ***
${STATE}      ${CURDIR}/.state
${ENV}        staging
# Multiplies every wait: 0.1 makes a run ten times faster.
${PACE}       1

*** Keywords ***
Call Service
    [Documentation]    Sends a request and waits for the answer.
    [Arguments]    ${what}    ${seconds}
    Log    ${ENV}: ${what}
    Wait    ${seconds}

Talk To Device
    [Arguments]    ${what}    ${seconds}
    Log    device: ${what}
    Wait    ${seconds}

Drive Browser
    [Arguments]    ${what}    ${seconds}
    Log    browser: ${what}
    Wait    ${seconds}

Wait
    [Arguments]    ${seconds}
    ${wait}=    Evaluate    ${seconds} * ${PACE}
    Sleep    ${wait}

First Attempt Fails
    [Documentation]    Fails once, then passes when it is rerun.
    [Arguments]    ${message}
    ${name}=    Evaluate    "".join(c for c in $TEST_NAME if c.isalnum())
    ${again}=    Run Keyword And Return Status    File Should Exist    ${STATE}/${name}
    IF    ${again}
        Remove File    ${STATE}/${name}
    ELSE
        Create File    ${STATE}/${name}
        Fail    ${message}
    END
"""


def main():
    root = Path(sys.argv[1])
    if root.exists():
        # Only ever replace a project this script wrote.
        if not (root / "shop.resource").exists():
            sys.exit(f"{root} exists and is not the demo project")
        for name in ("api", "devices", "web", ".state"):
            shutil.rmtree(root / name, ignore_errors=True)
    rng = random.Random(7)
    total = 0
    root.mkdir(parents=True, exist_ok=True)
    (root / "shop.resource").write_text(RESOURCE, encoding="utf-8")
    for file, (doc, tags, keyword, groups) in SUITES.items():
        path = root / file
        path.parent.mkdir(parents=True, exist_ok=True)
        lines = ["*** Settings ***", f"Documentation    {doc}", "Resource         ../shop.resource",
                 f"Test Tags        {tags}", "", "*** Test Cases ***"]
        for template, variants in groups:
            for index, variant in enumerate(variants):
                name = template.format(variant)
                seconds = round(min(rng.lognormvariate(-1.55, 0.75), 2.6), 2)
                extra = ["smoke"] if index == 0 else ["regression"]
                if seconds > 0.6:
                    extra.append("slow")
                lines += [name, f"    [Tags]    {'    '.join(extra)}"]
                if name in SKIPPED:
                    lines.append(f"    Skip    {SKIPPED[name]}")
                lines.append(f"    {keyword}    {name.lower()}    {seconds}")
                if name in FLAKY:
                    lines.append(f"    First Attempt Fails    {FLAKY[name]}")
                if name in BROKEN:
                    lines.append(f"    Fail    {BROKEN[name]}")
                lines.append("")
                total += 1
        path.write_text("\n".join(lines), encoding="utf-8")
    print(f"{total} tests in {len(SUITES)} suites: {root}")


if __name__ == "__main__":
    main()
