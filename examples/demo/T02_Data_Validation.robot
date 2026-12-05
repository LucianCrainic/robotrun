*** Settings ***
Documentation    T02 · Data validation: input rules, templates and literal names.
Test Tags    validation

*** Test Cases ***
T02-TC01 Required Fields Are Enforced
    [Tags]    smoke
    Should Not Be Empty    username

T02-TC02 Email Addresses Are Checked
    [Documentation]    A templated test: each row is one iteration.
    [Tags]    regression
    [Template]    Should Contain
    user@example.com      @
    admin@example.org     @

T02-TC03 Literal * Question ?
    [Documentation]    Wildcard characters in a test name are selected literally.
    [Tags]    literal
    Log    Only this test runs, never a pattern match.

T02-TC04 Numeric Boundaries Accept Minimum And Maximum Values
    [Documentation]    A long name shows how the explorer elides labels.
    [Tags]    regression
    FOR    ${value}    IN    0    100
        Should Be True    0 <= ${value} <= 100
    END
