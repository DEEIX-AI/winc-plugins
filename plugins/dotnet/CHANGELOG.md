# Changelog

## 1.3.2

- List this plugin under `languages` in the Winc plugin catalog.

## 1.3.1

- Remove a wrong statement about language servers and formatters from the README.

## 1.3.0

- Support `.NET` solutions and projects one or two levels below the opened folder.
- Build, Test, Clean and Restore run in the folder of the solution or project nearest to the current
  file. Without one above the file, they use the only solution or project in the direct subfolders.
- Build, Test, Clean and Restore use the solution when a folder holds one solution and project files.
- Requires Winc 0.3.539 or later.

## 1.2.0

- Add Publish, Publish to Folder, and Publish with Profile commands using `dotnet publish` with the
  `Release` configuration by default.
- Add a folder context menu entry for Publish and inputs for selecting a publish output directory
  or an existing `.pubxml` publish profile.

## 1.1.1

- Adopt the versioned plugin manifest and repository layout.

## 1.1.0

- Plugin toolbar buttons for Run F# Script in `.fsx` files, and for Build and Test in source and
  project files of .NET projects.

## 1.0.0

- First release.
- Run C# File for single-file apps (.NET 10 and later) and Run F# Script with `dotnet fsi`.
- Run and Watch Run with a remembered project file, Build with diagnostics in the editor, Test,
  Clean and Restore.
