*** Settings ***
Documentation    L02 · Search: about 50 seconds.
Resource    steps.resource
Test Tags    search

*** Test Cases ***
L02-TC01 Search By Keyword
    [Tags]    smoke
    Steps    4    3s

L02-TC02 Filters Narrow Results
    [Documentation]    Writes to the console while it runs.
    FOR    ${filter}    IN    price    brand    rating
        Step    3s
        Log To Console    applied ${filter} filter
    END

L02-TC03 Slow Index Rebuild
    [Documentation]    Fails on its 12 second timeout.
    [Timeout]    12 seconds
    Step    20s

L02-TC04 Paginate Results
    Steps    6    2s
