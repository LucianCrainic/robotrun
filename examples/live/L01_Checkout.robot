*** Settings ***
Documentation    L01 · Checkout: about 45 seconds.
Resource    steps.resource
Test Tags    checkout

*** Test Cases ***
L01-TC01 Add Item To Cart
    [Tags]    smoke
    Step    3s
    Step    3s
    Step    3s

L01-TC02 Apply Discount Code
    [Documentation]    Fails after 8 seconds.
    Step    4s
    Step    4s
    Should Be Equal    10%    15%

L01-TC03 Pay With Saved Card
    Steps    5    2s

L01-TC04 Ship Internationally
    [Documentation]    Skipped after 3 seconds.
    Step    3s
    Skip    Carrier sandbox unavailable

L01-TC05 Order Confirmation Email
    [Tags]    smoke
    Steps    5    3s
