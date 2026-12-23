*** Settings ***
Documentation    T03 · System integration: startup, status and shared keywords.
Resource    common.resource
Test Tags    integration
Test Timeout    10 seconds

*** Test Cases ***
T03-TC01 System Initialization
    [Documentation]    Continuation lines appear in the inspector.
    ...    The test uses only Robot's BuiltIn library.
    [Tags]    smoke
    Log    Initialized

T03-TC02 Verify System Status
    [Tags]    regression
    Should Be True    ${True}

T03-TC03 Shared Keyword From Resource
    [Documentation]    Resource files provide keywords but never appear as suites.
    [Tags]    regression
    Reusable Keyword
