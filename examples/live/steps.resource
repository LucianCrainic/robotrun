*** Keywords ***
Step
    [Documentation]    One unit of work: Robot draws a dot in the console as it ends.
    [Arguments]    ${seconds}=2s
    Sleep    ${seconds}

Steps
    [Documentation]    ${count} steps of ${seconds} each.
    [Arguments]    ${count}    ${seconds}=2s
    FOR    ${i}    IN RANGE    ${count}
        Step    ${seconds}
    END
