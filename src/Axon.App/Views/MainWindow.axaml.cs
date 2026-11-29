using System;
using System.Linq;
using System.Threading.Tasks;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Layout;
using Avalonia.Platform.Storage;
using Axon.App.ViewModels;

namespace Axon.App.Views;

public partial class MainWindow : Window
{
    public MainWindow()
    {
        InitializeComponent();
        DataContextChanged += (_, _) =>
        {
            if (DataContext is MainViewModel vm)
            {
                vm.PickFirmwareAsync = PickFirmwareAsync;
                vm.ConfirmAsync = ConfirmAsync;
            }
        };
    }

    private async Task<string?> PickFirmwareAsync()
    {
        var files = await StorageProvider.OpenFilePickerAsync(new FilePickerOpenOptions
        {
            Title = "Choose a firmware file (.sfm)",
            AllowMultiple = false,
            FileTypeFilter = new[] { new FilePickerFileType("Axon firmware (*.sfm)") { Patterns = new[] { "*.sfm" } } },
        });
        return files.FirstOrDefault()?.TryGetLocalPath();
    }

    private async Task<bool> ConfirmAsync(string title, string message, string confirmText)
    {
        var dialog = new ConfirmDialog(title, message, confirmText);
        return await dialog.ShowDialog<bool>(this);
    }
}

/// <summary>A small modal yes/no box, built in code so it works the same on every platform.</summary>
internal sealed class ConfirmDialog : Window
{
    public ConfirmDialog(string title, string message, string confirmText)
    {
        Title = title;
        Width = 560;
        SizeToContent = SizeToContent.Height;
        CanResize = false;
        WindowStartupLocation = WindowStartupLocation.CenterOwner;

        var cancel = new Button { Content = "Cancel", MinWidth = 90 };
        var confirm = new Button { Content = confirmText, MinWidth = 90 };
        cancel.Click += (_, _) => Close(false);
        confirm.Click += (_, _) => Close(true);

        Content = new StackPanel
        {
            Margin = new Thickness(20),
            Spacing = 18,
            Children =
            {
                new TextBlock { Text = message, TextWrapping = Avalonia.Media.TextWrapping.Wrap },
                new StackPanel
                {
                    Orientation = Orientation.Horizontal,
                    HorizontalAlignment = HorizontalAlignment.Right,
                    Spacing = 10,
                    Children = { cancel, confirm },
                },
            },
        };
    }
}
