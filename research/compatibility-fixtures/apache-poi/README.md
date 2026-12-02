# External Office compatibility fixtures

These are test documents, not a runtime dependency. No Apache POI, Java,
JavaScript, or Node.js engine is used to read or write them in Wxele.

Source: [Apache POI test-data/spreadsheet](https://github.com/apache/poi/tree/f66927954a29cf1f5b86614fdf1816e6321c8aea/test-data/spreadsheet),
revision `f66927954a29cf1f5b86614fdf1816e6321c8aea`, retrieved 2026-11-20.
The upstream `legal/LICENSE` and `legal/NOTICE` are included alongside the files.

| File | SHA256 |
| --- | --- |
| SimpleChart.xls | 8FBEF881F6D869515ECA2C36DDE5B74BC5FFC900EC586B01D0B547234E111569 |
| SimpleScatterChart.xls | 514E82CEDA320555FD8ECF7B72DE55E4AEB3641F778C6447FB5073B50A691444 |
| WithChart.xls | E72315361DA2E7A59D50AD5F8B92DD7464004661014B2AB9B462C2C6A48B70F1 |
| ExcelPivotTableSample.xlsx | F0EF1D61C9F3D8B27B18A876B8E24676314C6450ED64A725A7BFAA603FDD67E3 |
| simple.doc | 4876E828E62D490FA188C7C4E47013E2E0DFDF02F5903DFD374BC0D2B2049CA1 |
| footnote.doc | 81A18AC63010789CA08C28DE107658A308C758A3CFC667A6EDF11FFE888D3E13 |
| basic_test_ppt_file.ppt | E8FD4C38AD72CE3735ACBCA0B60DD5870FB60F819C169E3947D166F4F1BCC79D |

The DOC fixture comes from [Apache POI test-data/document](https://github.com/apache/poi/blob/f66927954a29cf1f5b86614fdf1816e6321c8aea/test-data/document/simple.doc)
at the same revision. It covers a Unicode edit in a Word document with cached
layout and proofing data, followed by save as DOC and reopening.
The [footnote and endnote fixture](https://github.com/apache/poi/blob/f66927954a29cf1f5b86614fdf1816e6321c8aea/test-data/document/footnote.doc)
has an empty header story and a retained table of zero header positions.

The PPT fixture comes from [Apache POI test-data/slideshow](https://github.com/apache/poi/blob/f66927954a29cf1f5b86614fdf1816e6321c8aea/test-data/slideshow/basic_test_ppt_file.ppt)
at the same revision. It covers a Unicode title edit, saving as PPT, and
reopening the presentation.

The XLSX fixture covers refreshing an existing cross-tab sourced from a cell
range and an existing filtered pivot sourced from a named table. Both results
are checked after saving to XLSX and reopening.

Record decoding follows Microsoft's [MS-XLS chart sheet structure](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-xls/2c90d75b-c926-45aa-8ff2-9d4483f51831),
[BRAI references](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-xls/c4e36e61-6c17-4a75-b414-f33803c7456b),
and [chart data cache](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-xls/e21d24e4-e71f-4fdc-8107-7f0d6a6efa6a).

These documents supplement synthetic record tests. Passing them does not
establish full XLS chart compatibility or matching printed output in Excel.
