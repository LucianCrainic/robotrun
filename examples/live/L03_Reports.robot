*** Settings ***
Documentation    L03 · Reports: about 55 seconds.
Resource    steps.resource
Test Tags    reports

*** Test Cases ***
L03-TC01 Daily Report
    [Tags]    smoke
    Steps    10    1.5s

L03-TC02 Export CSV
    [Documentation]    Fails after 6 seconds.
    Step    3s
    Step    3s
    Should Contain    name,total    amount

L03-TC03 Archive Old Reports
    Steps    4    4s

L03-TC04 Email Summary
    Steps    6    3s
