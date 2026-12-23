*** Settings ***
Documentation    T01 · Authentication: sign-in, lockout and session handling.
Test Tags    authentication
Test Setup    Log    Preparing authentication test

*** Test Cases ***
T01-TC01 Valid Login
    [Documentation]    A passing smoke test with static metadata.
    [Tags]    smoke    regression
    Should Be Equal    welcome    welcome

T01-TC02 Invalid Password
    [Documentation]    A deliberate failure for the results inspector.
    [Tags]    regression    unstable
    Should Be Equal    denied    accepted

T01-TC03 Account Locks After Three Attempts
    [Tags]    regression
    ${attempts}=    Set Variable    ${3}
    Should Be True    ${attempts} >= 3

T01-TC04 Session Expired
    [Tags]    smoke
    Skip    Demonstrates a skipped test
